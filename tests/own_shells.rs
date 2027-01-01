//! **The shells with an anatomy of their own, on the card** (ADR 0020): each is drawn through the painter
//! the render thread calls. That nothing the plain shell can do is out of reach in any of them, that none
//! paints where it did not say (the frame would leave dirt there), and that at rest each is one picture.
//! And that an empty desk's shell (ADR 0021) lies under the windows: over them it holds its bands only.
//! Needs a hardware Direct3D device, as the program does.

use niriwin::model::bar::{pill, BarSnapshot};
use niriwin::model::config::Config;
use niriwin::model::drawers::{Kind, Why};
use niriwin::model::frame::Box2;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Motion;
use niriwin::model::skin::{Skin, SKINS};
use niriwin::shell::frame::{self, notifs, panels, Hit, Mon, Slider};
use niriwin::shell::gpu::{Gpu, Kind as Surface};
use niriwin::shell::{bar, bar_data, overlay};

use crate::PROGRAM as ONE;

const W: i32 = 1600;
const H: i32 = 900;
const W_F: f32 = W as f32;

/// Something of everything on the top band, every drawer on an edge.
const ARRANGED: &str = r#"
[shell]
dashboard = true
launcher = true
session = true
session-edge = "top"
session-zone = "right"
osd = true
osd-edge = "bottom"
notifications = true
notifications-zone = "left"
[shell.top]
widgets = [
  { kind = "logo", zone = "left" },
  { kind = "workspaces", zone = "left" },
  { kind = "dashboard", zone = "center" },
  { kind = "weather", zone = "right" },
  { kind = "notifications", zone = "right" },
  { kind = "keyboard", zone = "right" },
  { kind = "clock", zone = "right" },
]
"#;

fn own() -> impl Iterator<Item = Skin> {
    SKINS.into_iter().filter(|k| k.own())
}

fn gpu() -> Gpu {
    niriwin::shell::icon_font::resolve().expect("an icon font");
    Gpu::create(&std::env::temp_dir()).expect("a hardware Direct3D device")
}

/// Workspace 1 has a window, 2 has none; three in all.
fn show(id: MonitorId, active: usize) {
    show_with(id, active, vec![]);
}

fn show_with(id: MonitorId, active: usize, floats: Vec<(WindowId, Option<String>)>) {
    let on = |i: usize| if i == 0 { vec![(WindowId(1), vec![Some("C:\\Windows\\explorer.exe".to_string())])] } else { vec![] };
    let pills = (0..3).map(|i| pill(format!("{}", i + 1), i == active, &on(i))).collect();
    bar::show(BarSnapshot { monitor: id, pills, floats, sunken: false, zones: vec![], shelf: None, tasks: Default::default(), motion: Motion::Workspace { dy: 0.0 } });
}

fn dress(skin: Skin, id: MonitorId, active: usize) {
    let mut cfg = Config::parse(ARRANGED);
    cfg.frame.skin = skin;
    bar::configure(&cfg);
    bar_data::freeze(bar_data::Data { volume: Some((50, false)), brightness: Some(Some(40)), wifi: Some(Some(true)), bluetooth: Some(Some(true)), night_light: Some(false), dnd: Some(false), mic: Some((50, false)), cpu: Some(10.0), ram: Some(40.0), ..Default::default() });
    niriwin::shell::skin::fix_screen(Some(std::sync::Arc::new([0x40, 0x50, 0x60, 0xFF].repeat((W * H) as usize))));
    frame::set_hosting(true);
    {
        let mut st = frame::state();
        st.settings = frame::Settings { skin, shell: cfg.worn(), ..Default::default() };
        st.mons.clear();
        st.snaps.clear();
        let mut m = Mon::offscreen(id, W, H, 1.0);
        m.drawers.apply_shell(&st.settings.shell);
        m.drawers.motions = skin.drawers();
        st.mons.push(m);
    }
    show(id, active);
}

fn undress() {
    notifs::clear();
    bar::configure(&Config::default());
    niriwin::shell::skin::fix_screen(None);
    frame::set_hosting(false);
    let mut st = frame::state();
    st.settings = frame::Settings::default();
    st.mons.clear();
    st.snaps.clear();
}

/// Frames for `ms`, 60 a second, on a clock of the test's own; `each` sees every one.
fn run(gpu: &Gpu, id: MonitorId, now: &mut f64, ms: f64, mut each: impl FnMut(&[u8], &[Box2])) -> Vec<u8> {
    let mut last = Vec::new();
    for _ in 0..(ms / 16.667) as usize {
        *now += 1000.0 / 60.0;
        // Both layers, as the render thread has them: the one under the windows first.
        let mut both = Vec::new();
        if let Some((px, painted)) = frame::low_offscreen(gpu, id, *now).expect("a frame under") {
            each(&px, &painted);
            both = px;
        }
        if frame::state().settings.skin.own() {
            let (px, painted) = frame::own_offscreen(&gpu.kit, id, *now).expect("a frame");
            each(&px, &painted);
            both.extend(px);
        } else if frame::state().settings.skin == Skin::Amber {
            let (w, h) = { let st = frame::state(); (st.mons[0].w as u32, st.mons[0].h as u32) };
            both.extend(gpu.kit.offscreen(w, h, |kit| frame::paint_offscreen(kit, id, *now)).expect("a frame"));
        } else {
            both.extend(frame::skin_offscreen(gpu, id, *now).expect("a frame"));
        }
        last = both;
    }
    last
}

fn ask(k: Kind, open: bool, now: f64) {
    let d = &mut frame::state().mons[0].drawers;
    if open {
        d.open(k, Why::Asked { visited: false }, now)
    } else {
        d.close(k, now)
    }
}

fn hits() -> Vec<Hit> {
    frame::state().mons[0].hits.iter().map(|h| h.1.clone()).collect()
}

#[test]
fn every_act_is_in_reach_in_every_shell() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, skin) in own().enumerate() {
        let id = MonitorId(78_100 + n as u64);
        dress(skin, id, 0);
        let mut now = 1000.0;
        run(&gpu, id, &mut now, 1500.0, |_, _| ());
        assert_eq!(frame::slots(id).len(), 7, "{skin:?} draws every widget it is given");
        ask(Kind::Dashboard, true, now);
        run(&gpu, id, &mut now, 1500.0, |_, _| ());
        let main = hits();
        for c in [panels::Ctl::Wifi, panels::Ctl::Bluetooth, panels::Ctl::NightLight, panels::Ctl::Dnd, panels::Ctl::Configurator] {
            assert!(main.contains(&Hit::Panel(c)), "{skin:?} opened has no {c:?}");
        }
        assert!(main.iter().any(|h| matches!(h, Hit::Slider(Slider::Volume, _) | Hit::Level(panels::Level::Volume, _))), "{skin:?}: the volume");
        assert!(main.iter().any(|h| matches!(h, Hit::Slider(Slider::Brightness, _) | Hit::Level(panels::Level::Brightness, _))), "{skin:?}: the brightness");
        assert!(main.contains(&Hit::Power) || main.contains(&Hit::Tab(2)), "{skin:?}: the way to the power verbs");
        ask(Kind::Dashboard, false, now);
        run(&gpu, id, &mut now, 1500.0, |_, _| ());
        assert!(!hits().contains(&Hit::Panel(panels::Ctl::Wifi)), "{skin:?}: a closed panel takes no click");
        ask(Kind::Session, true, now);
        run(&gpu, id, &mut now, 1500.0, |_, _| ());
        assert!((0..4).all(|i| hits().contains(&Hit::SessionButton(i))), "{skin:?}: the power verbs");
        ask(Kind::Session, false, now);
        notifs::push_always("Mail".into(), "Marta".into(), "Hello".into());
        let note = notifs::list()[0].id;
        run(&gpu, id, &mut now, 1500.0, |_, _| ());
        assert!(hits().contains(&Hit::NotifClose(note)), "{skin:?}: a message can be sent away");
        notifs::clear();
    }
    undress();
}

/// [`dress`] with animations off: what is asked for is there in the next frame.
fn dress_still(skin: Skin, id: MonitorId) {
    dress(skin, id, 0);
    frame::state().settings.anim_scale = 0.0;
    frame::state().mons[0].drawers.set_anim_scale(0.0);
}

/// Whether `hits` have a slider of each of these.
fn slides(hits: &[Hit], volume: bool, brightness: bool) -> bool {
    let has = |s: Slider, l: panels::Level| hits.iter().any(|h| matches!(h, Hit::Slider(x, _) if *x == s) || matches!(h, Hit::Level(x, _) if *x == l));
    has(Slider::Volume, panels::Level::Volume) == volume && has(Slider::Brightness, panels::Level::Brightness) == brightness
}

/// **A skin is how a drawer looks, never what is in it** (ADR 0024): the display of the volume had no brightness
/// in the five shells with a form of their own, and no way to its schedule.
#[test]
fn the_volume_display_has_both_sliders_and_the_schedule_in_every_skin() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, skin) in SKINS.into_iter().enumerate() {
        let id = MonitorId(79_300 + n as u64);
        dress_still(skin, id);
        let mut now = 1000.0;
        ask(Kind::Osd, true, now);
        run(&gpu, id, &mut now, 40.0, |_, _| ());
        assert!(slides(&hits(), true, true), "{skin:?}: {:?}", hits());
        assert!(hits().contains(&Hit::BrightnessSchedule), "{skin:?}: no way to the schedule");
        assert!(!hits().contains(&Hit::BrightnessAuto), "{skin:?}: the schedule is out unasked");
        frame::state().mons[0].schedule_open = true;
        run(&gpu, id, &mut now, 40.0, |_, _| ());
        assert!(slides(&hits(), true, true) && hits().contains(&Hit::BrightnessAuto), "{skin:?}: the schedule stands beside the sliders");
        for i in 0..6 {
            assert!(hits().iter().any(|h| matches!(h, Hit::Level(panels::Level::Period(k), _) if *k == i)), "{skin:?}: period {i} of the day");
        }
        // A notice that comes by itself takes their place.
        ask(Kind::Osd, false, now);
        run(&gpu, id, &mut now, 40.0, |_, _| ());
        *frame::NOTICE.lock().unwrap() = Some(("bedtime", "Night light on".into()));
        frame::state().mons[0].drawers.event_osd(now);
        run(&gpu, id, &mut now, 40.0, |_, _| ());
        assert!(slides(&hits(), false, false), "{skin:?}: a notice says one thing");
        // Asked for after it, the sliders are there again, and the schedule is not.
        ask(Kind::Osd, false, now);
        run(&gpu, id, &mut now, 40.0, |_, _| ());
        ask(Kind::Osd, true, now);
        run(&gpu, id, &mut now, 40.0, |_, _| ());
        *frame::NOTICE.lock().unwrap() = None;
        assert!(slides(&hits(), true, true), "{skin:?}: an old notice stands where the sliders were asked for");
        assert!(!hits().contains(&Hit::BrightnessAuto), "{skin:?}: the schedule came back by itself");
    }
    undress();
}

/// The shells of their own showed one message, the oldest; the rest went unseen.
#[test]
fn every_message_is_shown_the_newest_first_and_opens_to_its_whole_text_in_every_skin() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, skin) in SKINS.into_iter().enumerate() {
        let id = MonitorId(79_320 + n as u64);
        dress_still(skin, id);
        let mut now = frame::now_ms();
        for who in ["One", "Two", "Three"] {
            notifs::push_always("Mail".into(), who.into(), "A long letter. ".repeat(12));
        }
        run(&gpu, id, &mut now, 40.0, |_, _| ());
        let at = |id: u64| frame::state().mons[0].hits.iter().find(|h| h.1 == Hit::Notif(id)).map(|h| h.0);
        let list = notifs::list();
        assert_eq!(list.len(), 3, "{skin:?}");
        let boxes: Vec<Box2> = list.iter().map(|n| at(n.id).unwrap_or_else(|| panic!("{skin:?} does not show {}", n.summary))).collect();
        assert!(boxes.windows(2).all(|w| w[0].b <= w[1].t + 1.0), "{skin:?}: the newest on top, none over another: {boxes:?}");
        notifs::toggle_expand(list[1].id);
        run(&gpu, id, &mut now, 40.0, |_, _| ());
        let open = at(list[1].id).expect("still there");
        assert!(open.h() > boxes[1].h() + 30.0, "{skin:?}: a press opens it to its whole text");
        assert!(at(list[2].id).expect("still there").t >= open.b - 1.0, "{skin:?}: and the next makes room");
        notifs::clear();
    }
    undress();
}

/// What the settings say of the dashboard - weather, calendar, media and performance - holds under every skin:
/// a reading that changes changes its picture, on one page of it or another.
#[test]
fn the_dashboard_has_the_weather_the_calendar_the_song_and_the_loads_in_every_skin() {
    use niriwin::shell::sysinfo;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    frame::fix_time(Some(frame::LocalTime { year: 2026, month: 12, day: 25, weekday: 5, hour: 16, minute: 24 }));
    let sky = |t: f32| sysinfo::FrameData { weather: Some(niriwin::model::weather::Weather { temp_c: t, feels_c: t, condition: "Clear".into(), code: 113, icon: "sunny", humidity: 40, wind_kmh: 5.0, wind_dir: "SW".into(), high_c: t, low_c: t, area: String::new(), sun: None }), ..Default::default() };
    let mut lacks = Vec::new();
    for (n, skin) in SKINS.into_iter().enumerate() {
        let id = MonitorId(79_340 + n as u64);
        dress_still(skin, id);
        sysinfo::freeze(sky(3.0));
        let song = |title: &str| bar_data::Data { media: Some(Some(bar_data::Media { title: title.into(), artist: "Her".into(), position: Some(30.0), length: Some(200.0), ..Default::default() })), ..bar_data::current() };
        bar_data::freeze(song("One"));
        let mut now = 1000.0;
        ask(Kind::Dashboard, true, now);
        let mut seen = [false; 3];
        let (mut days, mut plays, mut seeks) = (false, false, false);
        for tab in 0..4 {
            {
                let mut st = frame::state();
                st.mons[0].tab = tab;
                st.mons[0].tab_anim.snap(tab as f64);
            }
            // The dashboard alone: the bands have a weather and a song of their own.
            let mut look = || {
                let px = run(&gpu, id, &mut now, 40.0, |_, _| ());
                let b = frame::state().mons[0].zones.dashboard;
                let px = &px[px.len() - (W * H * 4) as usize..];
                (b.t as i32..b.b as i32).flat_map(|y| px[((y * W + b.l as i32) * 4) as usize..((y * W + b.r as i32) * 4) as usize].to_vec()).collect::<Vec<u8>>()
            };
            let first = look();
            sysinfo::freeze(sky(27.0));
            let warm = look();
            seen[0] |= warm != first;
            bar_data::freeze(song("Another"));
            let other = look();
            seen[1] |= other != warm;
            bar_data::freeze(bar_data::Data { cpu: Some(95.0), ..bar_data::current() });
            seen[2] |= look() != other;
            bar_data::freeze(bar_data::Data { cpu: Some(10.0), ..song("One") });
            sysinfo::freeze(sky(3.0));
            days |= hits().contains(&Hit::Calendar);
            seeks |= hits().iter().any(|h| matches!(h, Hit::Level(panels::Level::Track, _)));
            plays |= hits().iter().any(|h| matches!(h, Hit::MediaPlayPause | Hit::Panel(panels::Ctl::PlayPause)));
        }
        for (what, there) in [("the weather", seen[0]), ("the song", seen[1]), ("the loads", seen[2]), ("the calendar", days), ("the song's play button", plays), ("another place in the song", seeks)] {
            if !there {
                lacks.push(format!("{skin:?}: {what}"));
            }
        }
    }
    frame::fix_time(None);
    sysinfo::freeze(Default::default());
    undress();
    assert!(lacks.is_empty(), "the dashboard lacks\n{}", lacks.join("\n"));
}

/// A form is made for a large screen; on a small or a narrow one it is drawn smaller, not past the sides.
#[test]
fn every_form_stands_whole_on_a_small_and_on_a_narrow_screen() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let mut off = Vec::new();
    for (n, skin) in own().enumerate() {
        for (k, (w, h)) in [(960, 540), (1080, 1920)].into_iter().enumerate() {
            let id = MonitorId(79_360 + 2 * n as u64 + k as u64);
            dress_still(skin, id);
            niriwin::shell::skin::fix_screen(Some(std::sync::Arc::new([0x40, 0x50, 0x60, 0xFF].repeat((w * h) as usize))));
            {
                let mut st = frame::state();
                let mut m = Mon::offscreen(id, w, h, 1.0);
                m.drawers.apply_shell(&st.settings.shell);
                m.drawers.set_anim_scale(0.0);
                st.mons[0] = m;
            }
            show(id, 0);
            let mut now = 1000.0;
            for kind in [Kind::Dashboard, Kind::Launcher, Kind::Session, Kind::Osd] {
                ask(kind, true, now);
                run(&gpu, id, &mut now, 20.0, |_, _| ());
                frame::state().mons[0].schedule_open = true;
                run(&gpu, id, &mut now, 40.0, |_, _| ());
                let st = frame::state();
                let out = |b: &Box2| b.l < -1.0 || b.t < -1.0 || b.r > w as f32 + 1.0 || b.b > h as f32 + 1.0;
                off.extend(st.mons[0].hits.iter().filter(|x| out(&x.0)).map(|x| format!("{skin:?} {w}x{h} {kind:?}: {:?} at {:?}", x.1, x.0)));
                drop(st);
                ask(kind, false, now);
                run(&gpu, id, &mut now, 20.0, |_, _| ());
            }
        }
    }
    undress();
    assert!(off.is_empty(), "{}", off.join("\n"));
}

/// Only what a frame says it painted is cleared and presented: a pixel outside would stay on the screen.
#[test]
fn nothing_is_painted_where_it_was_not_said() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, skin) in own().enumerate() {
        let id = MonitorId(78_200 + n as u64);
        dress(skin, id, 0);
        let mut now = 1000.0;
        let mut frames = 0;
        let mut look = |what: &str, now: &mut f64, ms: f64| {
            run(&gpu, id, now, ms, |px, painted| {
                frames += 1;
                // Every fourth frame is enough to catch a thing on its way.
                if frames % 4 != 0 {
                    return;
                }
                let stray = (0..H).step_by(2).flat_map(|y| (0..W).step_by(2).map(move |x| (x, y))).find(|(x, y)| {
                    px[((y * W + x) * 4 + 3) as usize] > 2 && !painted.iter().any(|b| b.grow(1.5).contains(*x as f32, *y as f32))
                });
                assert_eq!(stray, None, "{skin:?}, {what}: painted outside what it said");
            });
        };
        look("at rest", &mut now, 300.0);
        for (what, k) in [("the panel", Kind::Dashboard), ("the launcher", Kind::Launcher), ("the power verbs", Kind::Session), ("the volume", Kind::Osd)] {
            ask(k, true, now);
            look(what, &mut now, 500.0);
            ask(k, false, now);
            look(what, &mut now, 300.0);
        }
        notifs::push_always("Mail".into(), "Marta".into(), "Hello".into());
        look("a message", &mut now, 400.0);
        notifs::clear();
        show(id, 1);
        look("an empty desk", &mut now, 900.0);
    }
    undress();
}

#[test]
fn at_rest_a_shell_asks_for_no_frame_and_is_one_picture() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, skin) in own().chain([Skin::Glass]).enumerate() {
        for desk in [0, 1] {
            let id = MonitorId(78_300 + n as u64 * 2 + desk as u64);
            dress(skin, id, desk);
            let mut now = 1000.0;
            run(&gpu, id, &mut now, 1500.0, |_, _| ());
            for k in [Kind::Dashboard, Kind::Launcher, Kind::Osd] {
                ask(k, true, now);
                run(&gpu, id, &mut now, 700.0, |_, _| ());
                ask(k, false, now);
                run(&gpu, id, &mut now, 200.0, |_, _| ());
            }
            let a = run(&gpu, id, &mut now, 1800.0, |_, _| ());
            assert!(!frame::state().mons[0].look.moving, "{skin:?}, desk {desk}: still moving two seconds on");
            let b = run(&gpu, id, &mut now, 20.0, |_, _| ());
            assert!(a == b, "{skin:?}, desk {desk}: two pictures at rest");
        }
    }
    undress();
}

/// Reduced motion: whatever is asked for is there in the first frame.
#[test]
fn with_animations_off_everything_is_there_at_once() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, skin) in own().enumerate() {
        let id = MonitorId(78_400 + n as u64);
        dress(skin, id, 0);
        frame::state().settings.anim_scale = 0.0;
        frame::state().mons[0].drawers.set_anim_scale(0.0);
        let mut now = 1000.0;
        run(&gpu, id, &mut now, 20.0, |_, _| ());
        ask(Kind::Session, true, now);
        run(&gpu, id, &mut now, 20.0, |_, _| ());
        assert!(hits().contains(&Hit::SessionButton(3)), "{skin:?}");
        assert!(!frame::state().mons[0].look.moving, "{skin:?} moves");
    }
    undress();
}

fn staged() -> impl Iterator<Item = Skin> {
    SKINS.into_iter().filter(|k| k.stage())
}

/// The settings window opened on an empty desk was seen through the showcase's cut and could not be moved.
/// Over the windows a shell at rest is its bands and nothing else, whatever it does with the empty desk.
#[test]
fn an_empty_desks_shell_leaves_every_window_over_it() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, skin) in staged().enumerate() {
        let id = MonitorId(78_600 + n as u64);
        dress(skin, id, 0);
        let mut now = 1000.0;
        run(&gpu, id, &mut now, 1500.0, |_, _| ());
        assert!(!frame::state().mons[0].low.shown, "{skin:?}: a desk with a window is dressed");
        // A floating window, or one on every desk, is no reason to go away: it stands over the shell.
        show_with(id, 1, vec![(WindowId(9), None)]);
        let mut top = Vec::new();
        for i in 0..90 {
            now += 1000.0 / 60.0;
            assert!(frame::low_offscreen(&gpu, id, now).expect("a frame").is_some(), "{skin:?}: the empty desk is bare");
            top = if skin.own() { frame::own_offscreen(&gpu.kit, id, now).expect("a frame").0 } else { frame::skin_offscreen(&gpu, id, now).expect("a frame") };
            if i == 0 {
                assert!(frame::state().mons[0].look.moving, "{skin:?}: it is there at once, not arriving");
            }
        }
        let st = frame::state();
        let m = &st.mons[0];
        assert!(m.low.shown, "{skin:?}: nothing under the windows");
        let (t, b) = (m.edges[0].map_or(0.0, |e| e.b), m.edges[3].map_or(H as f32, |e| e.t));
        assert!(m.region.iter().all(|r| r.b <= t + 1.0 || r.t >= b - 1.0), "{skin:?} takes the mouse over the windows: {:?}", m.region);
        // (A band's shadow falls a little way into the desk.)
        let seen = (0..W * H).step_by(7).find(|i| {
            let y = (i / W) as f32;
            y > t + 60.0 && y < b - 60.0 && top[(i * 4 + 3) as usize] > 2
        });
        assert_eq!(seen, None, "{skin:?} paints over the windows");
        drop(st);
        show(id, 0);
        run(&gpu, id, &mut now, 2500.0, |_, _| ());
        assert!(!frame::state().mons[0].low.shown, "{skin:?}: a window came and the desk is still dressed");
        // Undressed for good: a thing still on its way when it went out of sight kept the loop drawing for ever.
        assert!(!frame::state().mons[0].look.moving, "{skin:?}: the desk is undressed and frames are still asked for");
    }
    undress();
}

/// Readings come every second or two, and most of them move nothing an empty desk shows.
#[test]
fn an_empty_desk_is_repainted_for_what_it_shows_and_not_for_every_reading() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, skin) in staged().enumerate() {
        let id = MonitorId(78_650 + n as u64);
        dress(skin, id, 1);
        let mut now = 1000.0;
        run(&gpu, id, &mut now, 1500.0, |_, _| ());
        let asks = || {
            {
                let mut st = frame::state();
                (st.mons[0].dirty, st.mons[0].low.load) = (false, false);
            }
            frame::data_changed();
            let st = frame::state();
            // (Glass draws the loads alone.)
            st.mons[0].dirty || st.mons[0].low.load
        };
        // (Traffic from the start: that there is any is the network glyph.)
        bar_data::freeze(bar_data::Data { down: Some(1.0e5), ..bar_data::current() });
        asks();
        assert!(!asks(), "{skin:?}: nothing changed, and it is painted again");
        let was = bar_data::current();
        bar_data::freeze(bar_data::Data { cpu: Some(10.2), down: Some(9.0e5), ..was.clone() });
        assert!(!asks(), "{skin:?}: painted for what it does not show");
        bar_data::freeze(bar_data::Data { cpu: Some(63.0), ..was });
        assert!(asks(), "{skin:?}: the processor's load moved and the desk shows the old one");
    }
    undress();
}

/// Whatever is sent to the bottom of the stack does not get under the empty desk's shell.
#[test]
fn a_window_sent_to_the_bottom_stays_over_the_empty_desks_shell() {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let id = MonitorId(78_700);
    dress(Skin::Glass, id, 0);
    frame::state().mons.clear();
    let info = niriwin::shell::monitors::MonitorInfo { id, device: String::new(), bounds: RECT { left: 0, top: 0, right: 90, bottom: 60 }, work_area: RECT { left: 0, top: 0, right: 90, bottom: 60 }, dpi: 96, primary: true, key: None, label: None };
    frame::sync(std::slice::from_ref(&info));
    let (low, _) = frame::under(id).expect("a layer under the windows");
    unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    let other = overlay::open(windows::core::w!("NiriWinSunkTest"), windows::core::w!("sunk"), Some(plain), overlay::Brush::None, WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, (0, 0, 40, 30)).expect("a window");
    unsafe {
        SetWindowPos(other, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW).expect("it sinks");
    }
    let below = |a: HWND, b: HWND| {
        let mut h = a;
        while let Ok(next) = unsafe { GetWindow(h, GW_HWNDNEXT) } {
            if next == b {
                return true;
            }
            h = next;
        }
        false
    };
    assert!(below(low, other), "the test's own ground: it did sink under");
    frame::pump(0);
    assert!(below(other, low), "the shell went under it again");
    // Nor does raising the layer bring it up.
    unsafe {
        let _ = SetWindowPos(low, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        assert!(below(other, low), "it was raised over a window");
        assert_eq!(GetWindowLongPtrW(low, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0, 0);
        let _ = DestroyWindow(other);
    }
    // A shell that dresses no desk keeps no such window.
    frame::state().settings.skin = Skin::Amber;
    frame::sync(std::slice::from_ref(&info));
    assert!(frame::under(id).is_none());
    frame::sync(&[]);
    undress();
}

#[test]
fn a_real_windows_swap_chain_takes_every_shell() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    unsafe extern "system" fn plain(h: windows::Win32::Foundation::HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
        unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, m, w, l) }
    }
    let open = || overlay::open(
        windows::core::w!("NiriWinOwnTest"),
        windows::core::w!("NiriWin own test"),
        Some(plain),
        overlay::Brush::None,
        overlay::EX_CLICK_THROUGH | windows::Win32::UI::WindowsAndMessaging::WS_EX_NOREDIRECTIONBITMAP,
        (0, 0, W, H),
    )
    .expect("a window");
    let hwnd = open();
    let surface = gpu.surface(Surface::Frame, hwnd, W, H).expect("a surface");
    let below = open();
    let under = gpu.surface(Surface::Frame, below, W, H).expect("a surface");
    // One chain through every shell and back to the plain one, as a live switch does it.
    for (n, skin) in own().chain([Skin::Glass, Skin::Amber]).enumerate() {
        let id = MonitorId(78_500 + n as u64);
        dress(skin, id, n % 2);
        let now = frame::now_ms();
        frame::state().mons[0].drawers.open(Kind::Dashboard, Why::Asked { visited: false }, now);
        for i in 0..14 {
            if i == 7 {
                frame::state().mons[0].drawers.close(Kind::Dashboard, frame::now_ms());
            }
            assert_eq!(frame::paint(&gpu, &surface, Some(&under), id), Ok(()), "{skin:?}, frame {i}");
        }
    }
    undress();
    drop((surface, under));
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(below);
    }
}

/// **The arrangement is the user's under every skin** (ADR 0024): the same widgets on the same edges in the same
/// zones and order, none over another, each under the pointer, and a drawer out of the edge it was put on.
#[test]
fn one_arrangement_stands_the_same_under_every_skin_and_answers() {
    use niriwin::model::bar_widgets::{Button, Kind as W, Zone};
    use niriwin::model::shell_config::Side;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let text = r#"
[shell]
dashboard = true
dashboard-edge = "left"
[shell.top]
widgets = [ { kind = "keyboard", zone = "left" }, { kind = "workspaces", zone = "left" }, { kind = "clock", zone = "center", date = true }, { kind = "power", zone = "right" } ]
[shell.left]
state = "band"
widgets = [ { kind = "clock", zone = "center" }, { kind = "workspaces", zone = "right" } ]
[shell.bottom]
state = "band"
widgets = [ { kind = "sysmon", zone = "right" }, { kind = "logo", zone = "right" } ]
"#;
    type Place = (Side, usize, W, Zone);
    let mut first: Option<Vec<Place>> = None;
    for (n, skin) in SKINS.into_iter().enumerate() {
        let id = MonitorId(78_700 + n as u64);
        dress(skin, id, 0);
        let mut cfg = Config::parse(text);
        cfg.frame.skin = skin;
        bar::configure(&cfg);
        {
            let mut st = frame::state();
            st.settings.shell = cfg.worn();
            let shell = st.settings.shell.clone();
            st.mons[0].drawers.apply_shell(&shell);
        }
        let mut now = 1000.0;
        let plain = |now: f64| gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, id, now)).expect("a frame");
        if skin == Skin::Amber { (0..40).for_each(|i| drop(plain(now + i as f64 * 17.0))) } else { run(&gpu, id, &mut now, 600.0, |_, _| ()); }
        let slots = frame::slots(id);
        let mut stand: Vec<Place> = slots.iter().map(|s| (s.side, s.index, s.kind, s.zone)).collect();
        stand.sort_by_key(|p| (p.0, p.1));
        assert_eq!(*first.get_or_insert_with(|| stand.clone()), stand, "{skin:?} stands otherwise");
        for (i, s) in slots.iter().enumerate() {
            assert!(s.at.l >= 0.0 && s.at.r <= W_F && s.at.t >= 0.0 && s.at.b <= H as f32, "{skin:?}: {:?} is off the screen: {:?}", s.kind, s.at);
            assert!(slots[i + 1..].iter().all(|o| o.side != s.side || o.at.intersect(&s.at).is_empty()), "{skin:?}: something lies over {:?}", s.kind);
            assert!(frame::edge_input(id, (s.at.l + s.at.r) / 2.0, (s.at.t + s.at.b) / 2.0, Button::Middle), "{skin:?}: {:?} hears no button", s.kind);
        }
        if skin.own() {
            ask(Kind::Dashboard, true, now);
            run(&gpu, id, &mut now, 1500.0, |_, _| ());
            let wifi = frame::state().mons[0].hits.iter().find(|h| h.1 == Hit::Panel(panels::Ctl::Wifi)).map(|h| h.0).unwrap_or_else(|| panic!("{skin:?}: the panel in its own form"));
            assert!(wifi.l < W_F / 2.0, "{skin:?}: out of the left edge: {wifi:?}");
        }
        undress();
    }
}

/// The names and the icons of the workspaces are shown or not by the widget's options, under every skin alike.
#[test]
fn the_workspaces_options_change_the_widget_under_every_skin() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, skin) in SKINS.into_iter().enumerate() {
        let wide = |k: usize, options: &str| {
            let id = MonitorId(78_750 + n as u64 * 4 + k as u64);
            dress(skin, id, 1);
            let mut cfg = Config::parse(&format!("[shell.top]\nwidgets = [ {{ kind = \"workspaces\", zone = \"left\"{options} }} ]\n"));
            cfg.frame.skin = skin;
            bar::configure(&cfg);
            frame::state().settings.shell = cfg.worn();
            let app = vec![(WindowId(1), vec![Some("C:\\Windows\\explorer.exe".to_string())])];
            bar::show(BarSnapshot { monitor: id, pills: vec![pill("1 \u{b7} Main".into(), false, &app), pill("2 \u{b7} Code".into(), true, &app)], floats: vec![], sunken: false, zones: vec![], shelf: None, tasks: Default::default(), motion: Motion::Workspace { dy: 0.0 } });
            let mut now = 1000.0;
            if skin == Skin::Amber { (0..3).for_each(|i| drop(gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, id, now + i as f64)))) } else { run(&gpu, id, &mut now, 60.0, |_, _| ()); }
            let s = frame::slots(id);
            undress();
            s[0].at.w()
        };
        let (all, no_names, no_icons, active) = (wide(0, ""), wide(1, ", names = \"none\""), wide(2, ", icons = \"none\""), wide(3, ", names = \"active\", icons = \"active\""));
        assert!(no_names < all - 20.0 && no_icons < all - 10.0, "{skin:?}: {all} with both, {no_names} without names, {no_icons} without icons");
        assert!(active < all && active > no_names.min(no_icons) * 0.5, "{skin:?}: {active} on the active one alone");
    }
}

/// Every shell has a ring, a hint, a strip and an overview of its own, none of which is Amber's, and no ring
/// touches the window it stands round.
#[test]
fn every_shell_rings_a_window_in_its_own_way_and_leaves_the_window_alone() {
    use niriwin::shell::dress::{self, Ring};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let hole = Box2::new(40.0, 40.0, 440.0, 340.0);
    let mut seen: Vec<(Skin, Vec<u8>)> = Vec::new();
    for skin in SKINS {
        let mut cfg = Config::default();
        cfg.frame.skin = skin;
        bar::configure(&cfg);
        let d = dress::now();
        assert_eq!(d.skin, skin);
        for came in [0.0, 0.5, 1.0, 1.1] {
            let px = gpu.kit.offscreen(480, 380, |kit| dress::ring(kit, &d, Ring { hole, radius: 8.0, t: 3.0, lap: 1.0, rgb: 0xE0_A0_20, came, a: 1.0 }, 1.0)).expect("a ring");
            let a = |x: usize, y: usize| px[(y * 480 + x) * 4 + 3];
            let m = 3 + dress::reach(skin).ceil() as usize;
            for y in 0..380usize {
                for x in 0..480usize {
                    let inside = (50..430).contains(&x) && (50..330).contains(&y);
                    let outside = x + m < 39 || x > 440 + m || y + m < 39 || y > 340 + m;
                    assert!(!(inside || outside) || a(x, y) == 0, "{skin:?} at {came} paints at {x},{y}");
                }
            }
            if came == 1.0 {
                assert!((41..439).filter(|x| a(*x, 38) > 20).count() > 60, "{skin:?} has a line on top");
                assert!(seen.iter().all(|(k, q)| *q != px || panic!("{skin:?} is ringed as {k:?}")));
                seen.push((skin, px));
            }
        }
    }
    bar::configure(&Config::default());
}

/// An open loopback stream and its analysis were half of what the program cost at rest, for bars no one saw.
#[test]
fn the_sound_is_listened_to_only_while_its_bars_are_on_screen() {
    use niriwin::model::drawers::Drawers;
    use niriwin::shell::visualiser::listening;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    dress(Skin::Amber, MonitorId(78_900), 0);
    frame::step(false);
    assert!(!listening(), "the dashboard is closed: there is nothing to hear it for");
    let shown = |to: f64| {
        let mut st = frame::state();
        st.mons[0].drawers = Drawers::new(1.0);
        st.mons[0].drawers.dashboard.shown.go(to, 0.0);
    };
    shown(1.0);
    frame::step(false);
    assert!(!listening(), "another page of it");
    frame::state().mons[0].tab = 1;
    frame::step(false);
    assert!(listening(), "the media page is open");
    shown(0.0);
    frame::step(false);
    assert!(!listening(), "it has slid away");
    undress();
}

/// A machine at rest moves its load by a point or two with every reading, and each such glide was half a
/// second of frames, every two seconds, on every monitor with an empty desk. A busy one moves it by twenty.
#[test]
fn an_empty_desks_reading_is_there_at_once_however_far_it_went() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    // (Showcase has figures and no rings.)
    for (n, skin) in [Skin::Glass, Skin::Shade].into_iter().enumerate() {
        let id = MonitorId(78_950 + n as u64);
        dress(skin, id, 1);
        let mut now = 1000.0;
        run(&gpu, id, &mut now, 2500.0, |_, _| ());
        let mut reads = |cpu: f32| {
            bar_data::freeze(bar_data::Data { cpu: Some(cpu), ..bar_data::current() });
            run(&gpu, id, &mut now, 17.0, |_, _| ());
            let moving = frame::state().mons[0].look.moving;
            run(&gpu, id, &mut now, 2500.0, |_, _| ());
            moving
        };
        for cpu in [13.0, 70.0, 4.0] {
            assert!(!reads(cpu), "{skin:?}: a reading of {cpu} asks for more than its one frame");
        }
    }
    undress();
}

/// At rest only the loads of Glass's empty desk change, and only their drop is drawn: what is written is to
/// the byte what a whole paint writes, and the bands are left alone.
#[test]
fn the_loads_of_an_empty_desk_are_drawn_alone_and_right() {
    use niriwin::shell::skin::{written, Layer};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let id = MonitorId(78_990);
    unsafe extern "system" fn plain(h: windows::Win32::Foundation::HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
        unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, m, w, l) }
    }
    let open = || overlay::open(windows::core::w!("NiriWinLoadTest"), windows::core::w!("NiriWin load test"), Some(plain), overlay::Brush::None, overlay::EX_CLICK_THROUGH | windows::Win32::UI::WindowsAndMessaging::WS_EX_NOREDIRECTIONBITMAP, (0, 0, W, H)).expect("a window");
    let (a, b) = (open(), open());
    let (over, under) = (gpu.surface(Surface::Frame, a, W, H).expect("a surface"), gpu.surface(Surface::Frame, b, W, H).expect("a surface"));
    dress(Skin::Glass, id, 1);
    let settle = || {
        let t = std::time::Instant::now();
        while t.elapsed().as_millis() < 2000 {
            if !frame::step(false).is_empty() {
                frame::paint(&gpu, &over, Some(&under), id).expect("a frame");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    settle();
    // The first reading a dressed desk hears is about all of it.
    frame::data_changed();
    settle();
    assert!(frame::step(false).is_empty(), "it rests");
    let sheet = || written(&gpu, (id, Layer::Under)).expect("a sheet");
    let first = sheet();
    for cpu in [55.0, 7.0, 93.0] {
        bar_data::freeze(bar_data::Data { cpu: Some(cpu), ..bar_data::current() });
        frame::data_changed();
        assert_eq!(frame::step(false), vec![id], "a load that changed is a frame");
        assert_eq!(frame::state().mons[0].still, (true, false), "and none for the bands");
        frame::paint(&gpu, &over, Some(&under), id).expect("a frame");
        let alone = sheet();
        assert!(alone != first, "{cpu}: the new load is written");
        frame::repaint_all();
        frame::step(false);
        frame::paint(&gpu, &over, Some(&under), id).expect("a frame");
        assert!(alone == sheet(), "{cpu}: written alone it is not what a whole paint writes");
    }
    undress();
    drop((over, under));
    unsafe {
        let _ = (windows::Win32::UI::WindowsAndMessaging::DestroyWindow(a), windows::Win32::UI::WindowsAndMessaging::DestroyWindow(b));
    }
}

/// **What is drawn as a button is one**, in every shell and through the windows that take the mouse: the
/// catcher is under the point, and the press brings the drawer - also one whose switch is off, which only
/// keeps it from coming by itself.
#[test]
fn a_press_on_what_is_drawn_opens_it_in_every_shell_though_its_switch_is_off() {
    use windows::Win32::Foundation::{LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let mut dead = Vec::new();
    let mut pressed = 0;
    for (n, skin) in SKINS.into_iter().filter(|k| *k != Skin::Amber).enumerate() {
        for desk in [0, 1] {
            for on in [true, false] {
                let id = MonitorId(79_100 + n as u64 * 4 + desk as u64 * 2 + on as u64);
                dress(skin, id, desk);
                // (On the bottom edge: a press on the top one waits for an application bar's own window.)
                let mut cfg = Config::parse(&ARRANGED.replace("[shell.top]", "[shell.top]\nstate = \"off\"\n[shell.bottom]\nstate = \"band\""));
                cfg.frame.skin = skin;
                bar::configure(&cfg);
                frame::state().settings.shell = cfg.worn();
                frame::state().mons.clear();
                let all = RECT { left: 0, top: 0, right: W, bottom: H };
                let info = niriwin::shell::monitors::MonitorInfo { id, device: String::new(), bounds: all, work_area: all, dpi: 96, primary: true, key: None, label: None };
                frame::sync(std::slice::from_ref(&info));
                frame::state().mons[0].drawers.enabled = [on; 6];
                let mut now = frame::now_ms();
                run(&gpu, id, &mut now, 1500.0, |_, _| ());
                frame::pump(0);
                // The widgets that open a drawer, and what an empty desk has.
                use niriwin::model::bar_widgets::Kind as W;
                let mut buttons: Vec<(Box2, Kind)> = frame::slots(id).iter().filter_map(|s| match s.kind {
                    W::Logo => Some((s.at, Kind::Launcher)),
                    W::Dashboard | W::Weather | W::Notifications => Some((s.at, Kind::Dashboard)),
                    _ => None,
                }).collect();
                buttons.extend(frame::state().mons[0].low.hits.iter().filter(|h| h.1 == Hit::Logo).map(|h| (h.0, Kind::Launcher)));
                for (b, kind) in buttons {
                    let (x, y) = (((b.l + b.r) / 2.0) as i32, ((b.t + b.b) / 2.0).max(1.0) as i32);
                    let h = unsafe { WindowFromPoint(POINT { x, y }) };
                    let at = LPARAM(((y as isize) << 16) | x as isize);
                    unsafe {
                        SendMessageW(h, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(at));
                        SendMessageW(h, WM_LBUTTONUP, Some(WPARAM(0)), Some(at));
                    }
                    pressed += 1;
                    let mut st = frame::state();
                    if !st.mons[0].drawers.get(kind).is_open() {
                        dead.push(format!("{skin:?}, desk {desk}, switch {on}: {kind:?} at {x},{y}"));
                    }
                    st.mons[0].drawers.dismiss(now);
                }
                frame::sync(&[]);
                undress();
            }
        }
    }
    assert!(pressed > 20, "{pressed} buttons are not what the shells have");
    assert!(dead.is_empty(), "{} of {pressed} do nothing:\n{}", dead.len(), dead.join("\n"));
}
