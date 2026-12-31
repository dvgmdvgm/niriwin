//! **An edge that hides itself, on the card** (ADR 0023): in every shell, through the painters the render
//! thread calls. Away it leaves not one pixel and takes no click (the point of it is a screen that burns
//! in), out it is the picture it is without hiding, and on its way it paints only where it says.
//! Needs a hardware Direct3D device, as the program does.

use niriwin::model::bar::{pill, BarSnapshot};
use niriwin::model::config::Config;
use niriwin::model::drawers::{Kind, Why};
use niriwin::model::frame::Box2;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Motion;
use niriwin::model::shell_config::{Side, SIDES};
use niriwin::model::skin::{Skin, SKINS};
use niriwin::shell::frame::{self, notifs, Mon};
use niriwin::shell::gpu::Gpu;
use niriwin::shell::{bar, bar_data};

use crate::PROGRAM as ONE;

const W: i32 = 1300;
const H: i32 = 700;
/// Thirty frames a second are enough to catch a thing on its way.
const STEP: f64 = 1000.0 / 30.0;

fn gpu() -> Gpu {
    niriwin::shell::icon_font::resolve().expect("an icon font");
    Gpu::create(&std::env::temp_dir()).expect("a hardware Direct3D device")
}

/// Bands on top, left and bottom with something on each, all of them hiding when `hide`, and every drawer on.
fn config(skin: Skin, state: &str, hide: bool) -> Config {
    let mut text = format!("[shell]\nskin = \"{}\"\ndashboard = true\nlauncher = true\nsession = true\nosd = true\nnotifications = true\n", skin.word());
    for side in SIDES.into_iter().filter(|s| *s != Side::Right) {
        let list = if side == Side::Top { "" } else { "widgets = [ { kind = \"clock\", zone = \"center\" }, { kind = \"sysmon\", zone = \"right\" } ]\n" };
        text += &format!("[shell.{}]\nstate = \"{state}\"\nauto-hide = {hide}\n{list}", side.word());
    }
    let cfg = Config::parse(&text);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    cfg
}

fn dress(cfg: &Config, id: MonitorId) {
    let skin = cfg.frame.skin;
    // (Before the colours are made: Stickers' page goes by the clock.)
    frame::fix_time(Some(frame::LocalTime { year: 2027, month: 1, day: 2, weekday: 6, hour: 12, minute: 30 }));
    bar::configure(cfg);
    bar_data::freeze(bar_data::Data { volume: Some((50, false)), wifi: Some(Some(true)), cpu: Some(10.0), ram: Some(40.0), ..Default::default() });
    niriwin::shell::skin::fix_screen(Some(std::sync::Arc::new([0x40, 0x50, 0x60, 0xFF].repeat((W * H) as usize))));
    frame::set_hosting(true);
    {
        let mut st = frame::state();
        st.settings = frame::Settings { skin, shell: cfg.worn(), ..Default::default() };
        st.mons.clear();
        st.snaps.clear();
        let mut m = Mon::offscreen(id, W, H, 1.0);
        m.drawers.motions = skin.drawers();
        m.drawers.apply_shell(&st.settings.shell);
        st.mons.push(m);
    }
    let pills = (0..3).map(|i| pill(format!("{}", i + 1), i == 0, &if i == 0 { vec![(WindowId(1), vec![Some("C:\\Windows\\explorer.exe".to_string())])] } else { vec![] })).collect();
    bar::show(BarSnapshot { monitor: id, pills, floats: vec![], sunken: false, zones: vec![], shelf: None, tasks: Default::default(), motion: Motion::Workspace { dy: 0.0 } });
}

fn undress() {
    notifs::clear();
    bar::configure(&Config::default());
    niriwin::shell::skin::fix_screen(None);
    frame::fix_time(None);
    frame::set_hosting(false);
    let mut st = frame::state();
    st.settings = frame::Settings::default();
    st.mons.clear();
    st.snaps.clear();
}

/// One frame over the windows, and the rectangles it says it painted (Glass's shader takes none).
fn shot(gpu: &Gpu, id: MonitorId, now: f64) -> (Vec<u8>, Option<Vec<Box2>>) {
    let skin = frame::state().settings.skin;
    if skin.own() {
        let (px, on) = frame::own_offscreen(&gpu.kit, id, now).expect("a frame");
        (px, Some(on))
    } else if skin == Skin::Glass {
        (frame::skin_offscreen(gpu, id, now).expect("a frame"), None)
    } else {
        let px = gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, id, now)).expect("a frame");
        let on = frame::state().mons[0].region.iter().map(|b| b.grow(2.0)).collect();
        (px, Some(on))
    }
}

/// Frames for `ms` with the pointer resting at `at`.
fn run(gpu: &Gpu, id: MonitorId, now: &mut f64, ms: f64, at: (i32, i32), mut each: impl FnMut(&[u8], Option<&[Box2]>)) -> Vec<u8> {
    let mut last = Vec::new();
    for _ in 0..(ms / STEP) as usize {
        *now += STEP;
        frame::edge_pointer(at, true, *now);
        let (px, on) = shot(gpu, id, *now);
        each(&px, on.as_deref());
        last = px;
    }
    last
}

const DESK: (i32, i32) = (W / 2, H / 2);

fn at_side(side: Side) -> (i32, i32) {
    match side {
        Side::Top => (W / 3, 0),
        Side::Bottom => (W / 3, H - 1),
        Side::Left => (0, H / 2),
        Side::Right => (W - 1, H / 2),
    }
}

fn seen(px: &[u8]) -> Option<(i32, i32)> {
    px.chunks_exact(4).position(|p| p != [0, 0, 0, 0]).map(|i| (i as i32 % W, i as i32 / W))
}

fn nothing_left(what: &str, px: &[u8]) {
    assert_eq!(seen(px), None, "{what}: something is left on the screen");
    let st = frame::state();
    let m = &st.mons[0];
    assert!(m.region.is_empty() && m.hits.is_empty(), "{what}: takes the mouse at {:?}", m.region);
    assert!(!m.look.moving, "{what}: frames are still asked for");
    assert!(frame::slots(m.id).is_empty(), "{what}: a widget answers there");
}

#[test]
fn away_a_band_leaves_no_pixel_and_out_it_is_the_one_that_never_hides() {
    let gpu = gpu();
    for skin in SKINS {
        // One shell at a time: other files wait for the same lock with a clock running.
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let id = MonitorId(79_100 + skin as u64);
        dress(&config(skin, "band", false), id);
        let mut now = 100_000.0;
        let plain = run(&gpu, id, &mut now, 1500.0, DESK, |_, _| ());
        let cfg = config(skin, "band", true);
        dress(&cfg, id);
        let away = run(&gpu, id, &mut now, 1500.0, DESK, |_, _| ());
        nothing_left(&format!("{skin:?} at the start"), &away);
        for side in SIDES.into_iter().filter(|s| cfg.worn().edge(*s).hides()) {
            let what = format!("{skin:?}, {side:?}");
            run(&gpu, id, &mut now, 130.0, at_side(side), |px, _| assert_eq!(seen(px), None, "{what}: before the delay"));
            let mut frames = 0;
            let mut inside = |px: &[u8], on: Option<&[Box2]>| {
                frames += 1;
                let Some(on) = on.filter(|_| frames % 3 == 0) else { return };
                let stray = (0..H).step_by(2).flat_map(|y| (0..W).step_by(2).map(move |x| (x, y))).find(|(x, y)| px[((y * W + x) * 4 + 3) as usize] > 2 && !on.iter().any(|b| b.grow(1.5).contains(*x as f32, *y as f32)));
                assert_eq!(stray, None, "{what}: painted outside what it said");
            };
            let out = run(&gpu, id, &mut now, 1700.0, at_side(side), &mut inside);
            // Far from the other bands, which are away: the same picture.
            let e = frame::state().mons[0].edges[side as usize].unwrap_or_else(|| panic!("{what} did not come"));
            let (mut apart, mut any) = (0, 0);
            for y in (e.t as i32).max(80)..(e.b as i32).min(H - 80) {
                for x in (e.l as i32)..(e.r as i32) {
                    let i = ((y * W + x) * 4) as usize;
                    any += (plain[i + 3] > 0) as usize;
                    apart += (0..4).any(|c| plain[i + c].abs_diff(out[i + c]) > 3) as usize;
                }
            }
            if matches!(side, Side::Top | Side::Bottom) {
                for y in (e.t as i32)..(e.b as i32) {
                    for x in 200..W {
                        let i = ((y * W + x) * 4) as usize;
                        any += (plain[i + 3] > 0) as usize;
                        apart += (0..4).any(|c| plain[i + c].abs_diff(out[i + c]) > 3) as usize;
                    }
                }
            }
            // (Shade is words on the wallpaper: a few hundred pixels.)
            assert!(any > 200, "{what}: there is a band ({any})");
            // The side band begins higher with no band over it, and its widgets with it.
            assert!(side == Side::Left || apart * 100 <= any, "{what}: {apart} of {any} pixels are not the plain band's");
            assert!(any == 0 || !frame::state().mons[0].region.is_empty(), "{what}: out, it takes the mouse");
            let gone = run(&gpu, id, &mut now, 1700.0, DESK, &mut inside);
            nothing_left(&what, &gone);
        }
        undress();
    }
}

/// `off` is the other half of the same wish.
#[test]
fn an_edge_that_is_off_leaves_no_pixel_either() {
    let gpu = gpu();
    for skin in SKINS {
        // One shell at a time: other files wait for the same lock with a clock running.
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let id = MonitorId(79_200 + skin as u64);
        dress(&config(skin, "off", false), id);
        let mut now = 100_000.0;
        let px = run(&gpu, id, &mut now, 1500.0, DESK, |_, _| ());
        nothing_left(&format!("{skin:?} off"), &px);
        undress();
    }
}

/// The volume and a panel asked for by a key come though the bands are away, bring none, and leave nothing.
#[test]
fn what_is_asked_for_comes_without_the_bands() {
    let gpu = gpu();
    for skin in SKINS {
        // One shell at a time: other files wait for the same lock with a clock running.
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let id = MonitorId(79_300 + skin as u64);
        let cfg = config(skin, "band", true);
        dress(&cfg, id);
        let mut now = 100_000.0;
        run(&gpu, id, &mut now, 300.0, DESK, |_, _| ());
        for k in [Kind::Osd, Kind::Dashboard, Kind::Session, Kind::Launcher] {
            frame::state().mons[0].drawers.press(k, now);
            let px = run(&gpu, id, &mut now, 1200.0, DESK, |_, _| ());
            assert!(seen(&px).is_some(), "{skin:?}: {k:?} did not come");
            let out = frame::state().mons[0].out;
            assert!(SIDES.into_iter().filter(|s| cfg.worn().edge(*s).hides()).all(|s| out[s as usize] == 0.0), "{skin:?}: {k:?} brought a band");
            frame::state().mons[0].drawers.close(k, now);
            let px = run(&gpu, id, &mut now, 2200.0, DESK, |_, _| ());
            nothing_left(&format!("{skin:?} after {k:?}"), &px);
        }
        undress();
    }
}

/// A click lands where the band is drawn, on its way too, and a widget's panel keeps its band out.
#[test]
fn hits_go_with_the_band_and_a_panel_keeps_it() {
    let gpu = gpu();
    for skin in [Skin::Stickers, Skin::Shade, Skin::Notch] {
        // One shell at a time: other files wait for the same lock with a clock running.
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let id = MonitorId(79_400 + skin as u64);
        dress(&config(skin, "band", true), id);
        let mut now = 100_000.0;
        let at = || frame::slots(id).iter().find(|s| s.side == Side::Top && s.kind == niriwin::model::bar_widgets::Kind::Workspaces).map(|s| s.at.t);
        run(&gpu, id, &mut now, 160.0, at_side(Side::Top), |_, _| ());
        let mut tops = Vec::new();
        run(&gpu, id, &mut now, 1500.0, at_side(Side::Top), |_, _| tops.extend(at()));
        assert!(tops.len() > 2 && tops[0] < *tops.last().unwrap(), "{skin:?}: {tops:?}");
        undress();
    }
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    dress(&config(Skin::Amber, "band", true), MonitorId(79_490));
    let mut now = 100_000.0;
    run(&gpu, MonitorId(79_490), &mut now, 1500.0, at_side(Side::Top), |_, _| ());
    {
        let mut st = frame::state();
        st.mons[0].drawers.set_edge(Kind::Calendar, Side::Top);
        st.mons[0].drawers.open(Kind::Calendar, Why::Asked { visited: false }, now);
    }
    run(&gpu, MonitorId(79_490), &mut now, 1500.0, DESK, |_, _| ());
    // (The right edge is off, and never hides.)
    assert_eq!(frame::state().mons[0].out, [1.0, 0.0, 1.0, 0.0]);
    frame::state().mons[0].drawers.dismiss(now);
    let px = run(&gpu, MonitorId(79_490), &mut now, 1500.0, DESK, |_, _| ());
    nothing_left("Amber after a panel", &px);
    undress();
}

/// The render loop sleeps when nothing moves: it must not fall asleep one frame short of the edge.
#[test]
fn the_loop_stays_awake_until_the_last_of_a_slide_is_painted() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let id = MonitorId(79_500);
    dress(&config(Skin::Amber, "band", true), id);
    shot(&gpu, id, frame::now_ms());
    frame::step(false);
    assert!(!frame::animating());
    frame::state().mons[0].drawers.set_anim_scale(0.0);
    let now = frame::now_ms();
    frame::edge_pointer(at_side(Side::Top), true, now - 200.0);
    frame::edge_pointer(at_side(Side::Top), true, now);
    assert!(frame::animating(), "it is out and not painted yet");
    assert_eq!(frame::step(false), vec![id]);
    shot(&gpu, id, frame::now_ms());
    assert_eq!(frame::state().mons[0].out[0], 1.0);
    assert!(!frame::animating());
    // Something fullscreen, or the pointer on another monitor.
    frame::edge_pointer((W + 50, 0), true, frame::now_ms());
    assert_eq!((frame::step(false), frame::state().mons[0].out[0]), (vec![id], 0.0));
    undress();
}
