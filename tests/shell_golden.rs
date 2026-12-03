//! **Golden still frames of the Amber shell** (unified-shell, seam 2; one-shell ticket 14 took the
//! Frame's goldens away with the Frame look): each case is drawn offscreen through the very painter
//! the render thread uses and compared exactly with a PNG committed under `tests/golden/shell/`. A
//! failing case writes `<name>.actual.png` and `<name>.diff.png` (differing pixels red) beside its
//! golden.
//!
//! `NIRIWIN_GOLDEN=update cargo test --test shell_golden` rewrites the goldens.
//! Needs a hardware Direct3D device, as the program does (the test fails saying so without).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use niriwin::model::bar::{pill, BarSnapshot, ShelfView};
use niriwin::model::config::{Config, ShelfButton};
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Motion;
use niriwin::shell::frame::{self, Mon};
use niriwin::shell::{bar, gpu::Gpu, media_art, picture};

/// One test draws at a time: the bar's and the Frame's state are the program's.
static ONE: Mutex<()> = Mutex::new(());

const BAR_W: i32 = 1600;

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/shell")
}

fn gpu() -> Gpu {
    niriwin::shell::icon_font::resolve().expect("an icon font");
    niriwin::shell::widgets::preset::fix_clock("14:32");
    Gpu::create(&std::env::temp_dir()).expect("these goldens need a hardware Direct3D device, and none was found")
}

/// `actual` (premultiplied BGRA, `w` x `h`) against the golden `name`; `Err` carries the report.
/// Both sides go through the PNG encoder and the system decoder, so they are alike lossy.
fn check(name: &str, w: u32, h: u32, actual: &[u8], delta: i32, allowed: usize) -> Result<(), String> {
    let golden = dir().join(format!("{name}.png"));
    if std::env::var("NIRIWIN_GOLDEN").as_deref() == Ok("update") {
        std::fs::create_dir_all(dir()).unwrap();
        picture::png_of_bgra(w, h, actual, &golden).expect("a png");
        return Ok(());
    }
    let actual_png = dir().join(format!("{name}.actual.png"));
    picture::png_of_bgra(w, h, actual, &actual_png).expect("a png");
    let decode = |p: &Path| media_art::picture_full(p.to_str().unwrap());
    let Some((gw, gh, g)) = decode(&golden) else { return Err(format!("{name}: no golden at {}", golden.display())) };
    let (_, _, a) = decode(&actual_png).expect("the actual picture");
    if (gw, gh) != (w, h) {
        return Err(format!("{name}: golden is {gw}x{gh}, drawn {w}x{h}"));
    }
    let mut diff = vec![0u8; a.len()];
    let (mut bad, mut worst) = (0usize, 0i32);
    for (i, (pa, pg)) in a.chunks(4).zip(g.chunks(4)).enumerate() {
        let d = pa.iter().zip(pg).map(|(x, y)| (*x as i32 - *y as i32).abs()).max().unwrap();
        worst = worst.max(d);
        let is_bad = d > delta;
        bad += is_bad as usize;
        let o = i * 4;
        diff[o..o + 4].copy_from_slice(&if is_bad { [0, 0, 255, 255] } else { [pa[0] / 4, pa[1] / 4, pa[2] / 4, 255] });
    }
    eprintln!("{name}: {bad} pixels differ by more than {delta} (worst channel delta {worst})");
    if bad * 1_000_000 <= allowed * a.len() / 4 {
        let _ = std::fs::remove_file(&actual_png);
        return Ok(());
    }
    picture::png_of_bgra(w, h, &diff, &dir().join(format!("{name}.diff.png"))).expect("a png");
    Err(format!("{name}: {bad} pixels differ (allowed {allowed} per million, delta {delta}); see {}", actual_png.display()))
}

// ---- the bar ----

fn exe(_name: &str) -> Option<String> {
    None // no real program icons: they are the machine's, and load late
}

/// Everything the Frame reads from the machine, set by hand: the clock and date, the
/// uptime, the OS and user names (no media session, weather, sensors or tray in a test).
fn fix_the_world() {
    frame::fix_time(Some(frame::LocalTime { year: 2026, month: 1, day: 15, weekday: 4, hour: 14, minute: 32 }));
    niriwin::shell::sysinfo::freeze(niriwin::shell::sysinfo::FrameData {
        uptime: Some("up 3 hours, 12 minutes".into()),
        os: Some("Windows 11 Pro".into()),
        user: Some("User".into()),
        ..Default::default()
    });
}

fn snapshot(monitor: MonitorId) -> BarSnapshot {
    let n = |i: u64| WindowId(i);
    let pills = vec![
        pill("1 \u{b7} web".into(), false, &[(n(1), vec![exe("explorer.exe"); 3]), (n(2), vec![exe("System32\\notepad.exe")])]),
        pill("2 \u{b7} code".into(), true, &[(n(3), vec![exe("System32\\cmd.exe"); 2]), (n(4), vec![exe("explorer.exe")])]),
        pill("3".into(), false, &[]),
        pill("4".into(), false, &[(n(7), vec![exe("System32\\calc.exe")])]),
    ];
    BarSnapshot {
        monitor,
        pills,
        floats: vec![(n(20), exe("System32\\calc.exe")), (n(21), exe("System32\\notepad.exe"))],
        sunken: false,
        zones: vec![],
        shelf: Some(ShelfView { at: ShelfButton::Right, count: 3 }),
        motion: Motion::Workspace { dy: 0.0 },
    }
}

fn bar_data() -> niriwin::shell::bar_data::Data {
    use niriwin::shell::bar_data::{Battery, Data, Media};
    Data {
        cpu: Some(12.0),
        ram: Some(41.0),
        down: Some(1.2e6),
        up: Some(8.4e4),
        battery: Some(Some(Battery { percent: 82, charging: false, minutes_left: Some(220) })),
        volume: Some((64, false)),
        output: Some("Speakers".into()),
        mic: Some((80, false)),
        brightness: Some(Some(70)),
        wifi: Some(Some(true)),
        bluetooth: Some(Some(true)),
        network: Some(Some("Home-5G".into())),
        plan: Some(("Balanced".into(), vec!["Balanced".into()])),
        media: Some(Some(Media { title: "Says".into(), artist: "Nils Frahm".into(), album: "Spaces".into(), playing: true, position: Some(150.0), length: Some(394.0) })),
        layout: Some("EN".into()),
        layouts: Some(vec![("EN".into(), "English".into())]),
        game_mode: None,
        dnd: None,
        night_light: None,
    }
}

#[test]
fn the_bar_in_each_preset_matches_its_golden_exactly() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    niriwin::shell::bar_data::freeze(bar_data());
    // The Bar layout is the default's.
    frame::state().settings = frame::Settings::default();
    // Each preset at rest with its board's widgets; translucent ones over a desk colour, as
    // the system's backdrop would give it.
    let board = |p: &str| {
        let preset = niriwin::model::bar_style::Preset::parse(p).unwrap();
        let list: Vec<String> = niriwin::model::bar_widgets::board_layout(preset).iter().map(|w| format!("  {},", w.spelled())).collect();
        format!("[bar]\npreset = \"{p}\"\nwidgets = [\n{}\n]\n", list.join("\n"))
    };
    let cases: [(&str, String, Option<u32>); 1] = [("bar-A-amber", board("amber"), None)];
    let mut failed = vec![];
    for (i, (name, toml, desk)) in cases.iter().enumerate() {
        let cfg = Config::parse(toml);
        assert!(cfg.diagnostics.is_empty(), "{name}: {:?}", cfg.diagnostics);
        bar::configure(&cfg);
        let h = cfg.top_height() as i32;
        // The Bar layout's one entry for a monitor: the picture of a monitor as wide as the
        // bar and as tall as its band, so the whole picture is the band.
        let monitor = MonitorId(1000 + i as u64);
        bar::show(snapshot(monitor));
        niriwin::shell::widgets::preset::fix_desk(*desk);
        {
            let mut st = frame::state();
            st.mons.clear();
            st.mons.push(Mon::offscreen(monitor, BAR_W, h, 1.0));
        }
        let draw = |kit: &niriwin::shell::paint::Kit| frame::paint_offscreen(kit, monitor, 10_000.0);
        let px = gpu.kit.offscreen(BAR_W as u32, h as u32, draw).expect("a frame");
        if let Err(e) = check(name, BAR_W as u32, h as u32, &px, 0, 0) {
            failed.push(e);
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

// ---- the Amber painter on the other edges ----

/// The default Amber widgets on one band edge of the Bar layout (the top off), as the preset painter
/// draws it: a column on the sides, a row on the bottom.
fn amber_edge(name: &str, side: &str, w: i32, h: i32, thickness: i32, monitor: u64) {
    amber_edges(name, "off", side, w, h, thickness, monitor);
}

/// As [`amber_edge`], with the top edge in the `top` state.
fn amber_edges(name: &str, top: &str, side: &str, w: i32, h: i32, thickness: i32, monitor: u64) {
    use niriwin::model::bar_style::Preset;
    let list: Vec<String> = niriwin::model::bar_widgets::board_layout(Preset::Amber).iter().map(|w| format!("  {},", w.spelled())).collect();
    let edge = format!("state = \"band\"\nthickness = {thickness}\nwidgets = [\n{}\n]\n", list.join("\n"));
    let px = draw_edges(top, side, &edge, w, h, monitor, 1.0, 25);
    check(name, w as u32, h as u32, &px, 0, 0).unwrap();
}

/// The Bar layout's picture with the top in the `top` state and `side` set by `edge` (its section's
/// body), on a monitor of DPI 1 and `[shell] scale` = `ui`, as the render thread paints it.
fn draw_edges(top: &str, side: &str, edge: &str, w: i32, h: i32, monitor: u64, ui: f32, rounding: u32) -> Vec<u8> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    niriwin::shell::bar_data::freeze(bar_data());
    fix_the_world();
    frame::notifs::clear();
    let toml = format!("[shell]\nkind = \"bar\"\n[shell.top]\nstate = \"{top}\"\n[shell.{side}]\n{edge}\n");
    let cfg = Config::parse(&toml);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    bar::configure(&cfg);
    let monitor = MonitorId(monitor);
    bar::show(snapshot(monitor));
    frame::set_hosting(true);
    niriwin::shell::widgets::preset::fix_desk(None);
    {
        let mut st = frame::state();
        st.settings.shell = cfg.shell_settings();
        st.settings.ui_scale = ui;
        st.settings.rounding = rounding as f32;
        st.snaps = vec![snapshot(monitor)];
        st.mons.clear();
        st.mons.push(Mon::offscreen(monitor, w, h, ui));
    }
    let draw = |kit: &niriwin::shell::paint::Kit| frame::paint_offscreen(kit, monitor, 10_000.0);
    let _ = gpu.kit.offscreen(w as u32, h as u32, draw);
    let px = gpu.kit.offscreen(w as u32, h as u32, draw).expect("a frame");
    frame::set_hosting(false);
    frame::state().settings = frame::Settings::default();
    px
}

#[test]
fn the_left_band_with_the_default_widgets_matches_its_golden() {
    amber_edge("bar-left-amber", "left", 160, 1000, 48, 1300);
}

#[test]
fn the_bottom_band_with_the_default_widgets_matches_its_golden() {
    amber_edge("bar-bottom-amber", "bottom", 1600, 120, 36, 1301);
}

/// The default widgets on a band too short for them: the crowded zones end in a "+N" pill (one-shell
/// ticket 06), along a row and down a column.
#[test]
fn a_crowded_bottom_band_ends_its_zones_in_plus_n_pills() {
    amber_edge("bar-bottom-overflow", "bottom", 520, 120, 36, 1302);
}

#[test]
fn a_crowded_left_band_ends_its_zones_in_plus_n_pills() {
    amber_edge("bar-left-overflow", "left", 160, 300, 48, 1303);
}

/// The top band and the left band on (fused-edges): one shape, their inner corner a concave arc of
/// `[shell] rounding`, no hairline seam across the left band.
#[test]
fn the_top_and_left_bands_fuse_at_their_corner() {
    amber_edges("bar-top-left-amber", "band", "left", 640, 400, 48, 1304);
}

/// A rim beside the top band under `[shell] scale` 0.9 (the owner's, live): the rim starts where the
/// painted band ends, so no strip of desktop shows between them at the fused corner.
#[test]
fn a_rim_beside_the_top_band_leaves_no_gap_at_any_shell_scale() {
    let (w, h) = (400, 200);
    let px = draw_edges("band", "right", "state = \"rim\"", w, h, 1305, 0.9, 25);
    let x = w - 3;
    let holes: Vec<i32> = (0..80).filter(|y| px[((y * w + x) * 4 + 3) as usize] == 0).collect();
    assert!(holes.is_empty(), "rows of desktop in the rim's column: {holes:?}");
    check("bar-top-right-rim-0.9", w as u32, h as u32, &px, 0, 0).unwrap();
}

/// The hairline runs round the opening (the owner, live): at rounding 0 the top band's hairline stops
/// at the rim instead of crossing it, and along the rim the line goes on down its inner side, so the
/// rim is no wider than the line that comes out of the corner.
#[test]
fn the_hairline_runs_round_a_square_corner() {
    hairline_round_the_opening(0, 1306);
}

#[test]
fn the_hairline_runs_round_a_rounded_corner() {
    hairline_round_the_opening(10, 1307);
}

/// One picture a thread: a second Direct3D device on the same thread trips over the first's factory.
fn hairline_round_the_opening(rounding: u32, monitor: u64) {
    let (w, h) = (400, 200);
    let at = |px: &[u8], x: i32, y: i32| px[((y * w + x) * 4) as usize..((y * w + x) * 4 + 4) as usize].to_vec();
    let px = draw_edges("band", "right", "state = \"rim\"", w, h, monitor, 0.9, rounding);
    let t = (32.0f32 * 0.9).round() as i32;
    let rim_l = w - 9;
    let (line, fill) = (at(&px, 100, t - 1), at(&px, 100, t - 5));
    assert_ne!(line, fill, "the band has a hairline");
    assert_eq!(at(&px, w - 3, t - 1), fill, "rounding {rounding}: no hairline across the rim");
    assert_eq!(at(&px, rim_l, 150), line, "rounding {rounding}: the hairline runs down the rim's inner side");
    assert_eq!(at(&px, rim_l + 2, 150), fill, "rounding {rounding}: and only one pixel of it");
}
