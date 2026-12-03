//! **Every widget on the bar, drawn** (ADR 0008): one bar per widget kind, through the very
//! frame function the render thread uses, on an offscreen target - the widget stands somewhere,
//! has a width, and puts ink there. Plus what the goal names besides: a source with no data
//! keeps the widget's width, a translucent preset without the system backdrop is opaque, and
//! switching presets and back leaves the default bar exactly as it was.
//!
//! Needs a hardware Direct3D device, as the program does.

use std::sync::Mutex;

use niriwin::model::bar::{pill, BarSnapshot, ShelfView};
use niriwin::model::bar_style::{self as bs, Preset};
use niriwin::model::bar_widgets::{self as bw, Kind, Widget, Zone, KINDS};
use niriwin::model::config::{Config, ShelfButton};
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Motion;
use niriwin::shell::bar_data::{Battery, Data, Media};
use niriwin::shell::frame::{self, Mon};
use niriwin::shell::{bar, bar_data, gpu::Gpu};

/// The bar's state is the program's: one test draws at a time.
static ONE: Mutex<()> = Mutex::new(());
const W: i32 = 1600;

fn gpu() -> Gpu {
    let _ = niriwin::shell::icon_font::resolve();
    niriwin::shell::widgets::preset::fix_clock("14:32");
    Gpu::create(&std::env::temp_dir()).expect("a hardware device")
}

fn snap(monitor: u64) -> BarSnapshot {
    let w = |i| WindowId(i);
    BarSnapshot {
        monitor: MonitorId(monitor),
        pills: vec![
            pill("1".into(), true, &[(w(1), vec![Some("C:\\Windows\\explorer.exe".into())])]),
            pill("2".into(), false, &[]),
        ],
        floats: vec![(w(9), Some("C:\\Windows\\System32\\notepad.exe".into()))],
        sunken: false,
        tasks: Default::default(),
        zones: vec![],
        shelf: Some(ShelfView { at: ShelfButton::Right, count: 3 }),
        motion: Motion::Workspace { dy: 0.0 },
    }
}

fn data() -> Data {
    Data {
        cpu: Some(12.0),
        ram: Some(41.0),
        down: Some(1.2e6),
        up: Some(8.4e4),
        battery: Some(Some(Battery { percent: 82, charging: false, minutes_left: Some(220) })),
        volume: Some((64, false)),
        output: Some("Speakers".into()),
        mic: Some((80, false)),
        brightness: Some(None),
        wifi: Some(Some(true)),
        bluetooth: Some(Some(true)),
        network: Some(Some("Home-5G".into())),
        plan: Some(("Balanced".into(), vec!["Balanced".into()])),
        media: Some(Some(Media { title: "Says".into(), artist: "Nils Frahm".into(), playing: true, ..Media::default() })),
        layout: Some("EN".into()),
        layouts: Some(vec![("EN".into(), "English".into())]),
        game_mode: None,
        dnd: None,
        night_light: None,
    }
}

fn config_with(widgets: Vec<Widget>, preset: Preset) -> Config {
    let mut cfg = Config::default();
    cfg.bar_preset = preset;
    cfg.bar_style = bs::preset(preset, bs::Theme::Dark);
    cfg.shell_file.thickness[0] = Some(bs::preset_height(preset));
    cfg.bar_widgets = Some(widgets);
    cfg
}

/// The Bar layout's one entry for a monitor: the picture of a monitor as wide as the bar and as
/// tall as its band, drawn by the very painter the render thread uses. `desk` is the colour the
/// system's backdrop would give behind a translucent preset.
fn render(gpu: &Gpu, h: i32, s: &BarSnapshot, desk: Option<u32>) -> Vec<u8> {
    bar::show(s.clone());
    niriwin::shell::widgets::preset::fix_desk(desk);
    {
        let mut st = frame::state();
        st.mons.clear();
        st.mons.push(Mon::offscreen(s.monitor, W, h, 1.0));
    }
    let draw = |kit: &niriwin::shell::paint::Kit| frame::paint_offscreen(kit, s.monitor, 10_000.0);
    gpu.kit.offscreen(W as u32, h as u32, draw).expect("a frame")
}

fn px(p: &[u8], x: i32, y: i32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [p[i], p[i + 1], p[i + 2], p[i + 3]]
}

#[test]
fn every_widget_kind_stands_on_the_bar_with_a_width_and_ink() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    for (n, kind) in KINDS.iter().enumerate() {
        if *kind == Kind::Deaf {
            continue; // drawn only while the program is deaf; its own test below
        }
        if *kind == Kind::Tasks {
            continue; // stands as wide as the windows it lists: tests/shell_golden.rs draws it with some
        }
        if matches!(kind, Kind::Logo | Kind::FocusedTitle) {
            continue; // the left bar's items: the one painter draws them in a later ticket
        }
        let mut w = Widget::new(*kind, Zone::Center);
        if *kind == Kind::Custom {
            w.label = "Term".into();
        }
        let cfg = config_with(vec![w], Preset::Amber);
        bar::configure(&cfg);
        let s = snap(500 + n as u64);
        let pixels = render(&gpu, cfg.top_height() as i32, &s, None);
        let rects = niriwin::shell::widgets::preset::widget_rects(s.monitor);
        let (_, (l, t, r, b)) = *rects.first().unwrap_or_else(|| panic!("{kind:?} is not on the bar"));
        assert!(r > l && b > t, "{kind:?} has no width: {l}..{r}");
        let bg = px(&pixels, 2, 2);
        let ink = (l..r).flat_map(|x| (t..b).map(move |y| (x, y))).any(|(x, y)| px(&pixels, x, y) != bg);
        assert!(ink, "{kind:?} drew nothing in {l}..{r}");
    }
}

#[test]
fn a_reading_with_no_data_keeps_its_widgets_width() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for kind in [Kind::Sysmon, Kind::Keyboard] {
        let cfg = config_with(vec![Widget::new(kind, Zone::Left)], Preset::Amber);
        bar::configure(&cfg);
        let width = |d: Data, m: u64| {
            bar_data::freeze(d);
            let s = snap(m);
            render(&gpu, cfg.top_height() as i32, &s, None);
            let (_, (l, _, r, _)) = niriwin::shell::widgets::preset::widget_rects(s.monitor)[0];
            r - l
        };
        let full = width(data(), 600);
        let empty = width(Data::default(), 601);
        assert_eq!(full, empty, "{kind:?}: no data must not change the width");
    }
}

#[test]
fn a_translucent_preset_without_the_system_backdrop_is_opaque_in_its_own_colour() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    // The dropped Islands and Glass boards, as tokens: one shape that floats, one that does not.
    for (preset, shape) in [(1u64, bs::Shape::Islands), (2, bs::Shape::Plank)] {
        let mut cfg = config_with(bw::board_layout(Preset::Amber), Preset::Amber);
        (cfg.bar_style.shape, cfg.bar_style.material, cfg.bar_style.opacity) = (shape, bs::Material::Acrylic, 62);
        bar::configure(&cfg);
        let h = cfg.top_height() as i32;
        let bg = cfg.bar_style.colours(&cfg.palette, None).background;
        let want = [(bg & 0xFF) as u8, (bg >> 8 & 0xFF) as u8, (bg >> 16 & 0xFF) as u8, 255];
        let s = snap(700 + preset as u64);
        let opaque = render(&gpu, h, &s, None);
        // A point of the backdrop with nothing drawn on it: between two zones, mid-height.
        let rects = niriwin::shell::widgets::preset::widget_rects(s.monitor);
        let left_end = rects.iter().map(|(_, r)| r.2).filter(|x| *x < W / 3).max().unwrap_or(40);
        let x = match preset {
            2 => left_end + 30,
            _ => rects.iter().find(|(i, _)| cfg.widgets()[*i].kind == Kind::Workspaces).map(|(_, r)| r.0 - 2).unwrap(),
        };
        assert_eq!(px(&opaque, x, h / 2), want, "{preset:?} is not its opaque background at x={x}");
        // Over a desk, as the system's backdrop would give it: no longer the plain colour.
        let s = snap(710 + preset as u64);
        let through = render(&gpu, h, &s, Some(0x80_40_20));
        assert_ne!(px(&through, x, h / 2), want, "{preset:?} should show the backdrop through it");
    }
}

#[test]
fn switching_presets_and_back_leaves_the_default_bar_exactly_as_it_was() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let plain = Config::default();
    let monitor = 800;
    bar::configure(&plain);
    let before = render(&gpu, plain.top_height() as i32, &snap(monitor), None);
    for p in bs::PRESETS {
        let cfg = config_with(bw::board_layout(p), p);
        bar::configure(&cfg);
        let _ = render(&gpu, cfg.top_height() as i32, &snap(monitor), None);
    }
    bar::configure(&plain);
    // Born again at rest: a new monitor id is a first publication, as after a restart.
    let after = render(&gpu, plain.top_height() as i32, &snap(monitor + 1), None);
    assert!(before == after, "the default bar changed after a round of presets");
}

#[test]
fn the_deafness_glyph_stands_only_while_deaf() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let cfg = config_with(vec![Widget::new(Kind::Deaf, Zone::Right), Widget::new(Kind::Clock, Zone::Right)], Preset::Amber);
    bar::configure(&cfg);
    bar::set_deaf(false);
    let s = snap(900);
    render(&gpu, cfg.top_height() as i32, &s, None);
    assert!(!niriwin::shell::widgets::preset::widget_rects(s.monitor).iter().any(|(i, _)| *i == 0), "not deaf, no glyph");
    bar::set_deaf(true);
    let s = snap(901);
    render(&gpu, cfg.top_height() as i32, &s, None);
    assert!(niriwin::shell::widgets::preset::widget_rects(s.monitor).iter().any(|(i, _)| *i == 0), "deaf, the glyph");
    bar::set_deaf(false);
}

/// A program with no icon still shows something in its column: the same layout drawn once with a
/// real icon and once with none, and where the real icon stood the icon-less one is not blank.
#[test]
fn a_program_without_an_icon_draws_a_placeholder() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let cfg = config_with(vec![Widget::new(Kind::Workspaces, Zone::Center)], Preset::Amber);
    bar::configure(&cfg);
    let h = cfg.top_height() as i32;
    let with = |monitor: u64, exe: &str| {
        let mut s = snap(monitor);
        s.pills = vec![pill("1".into(), true, &[(WindowId(1), vec![Some(exe.into())])])];
        s.floats = vec![];
        render(&gpu, h, &s, None)
    };
    let real = with(950, "C:\\Windows\\explorer.exe");
    let none = with(951, "C:\\no\\such\\program.exe");
    let differ: Vec<(i32, i32)> =
        (0..W).flat_map(|x| (0..h).map(move |y| (x, y))).filter(|&(x, y)| px(&real, x, y) != px(&none, x, y)).collect();
    assert!(!differ.is_empty(), "explorer's icon drew nothing either");
    let (l, r) = (differ.iter().map(|p| p.0).min().unwrap(), differ.iter().map(|p| p.0).max().unwrap());
    let (t, b) = (differ.iter().map(|p| p.1).min().unwrap(), differ.iter().map(|p| p.1).max().unwrap());
    let under = px(&none, l, t);
    let ink = (l..=r).flat_map(|x| (t..=b).map(move |y| (x, y))).any(|(x, y)| px(&none, x, y) != under);
    assert!(ink, "the icon-less column is blank in {l}..={r} x {t}..={b}");
}
