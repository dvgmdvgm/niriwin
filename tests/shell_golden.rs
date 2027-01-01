//! **Golden still frames of the Amber shell** (unified-shell, seam 2; one-shell ticket 14 took the
//! Frame's goldens away with the Frame look): each case is drawn offscreen through the very painter
//! the render thread uses and compared exactly with a PNG committed under `tests/golden/shell/`. A
//! failing case writes `<name>.actual.png` and `<name>.diff.png` (differing pixels red) beside its
//! golden.
//!
//! `NIRIWIN_GOLDEN=update cargo test --test it shell_golden::` rewrites the goldens.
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
use crate::PROGRAM as ONE;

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

/// The monitors (the layer icon's cases, numbered from 1400) whose floating layer is sunken.
static SUNK: Mutex<Vec<u64>> = Mutex::new(Vec::new());

fn sunken_on(monitor: MonitorId) -> bool {
    SUNK.lock().unwrap_or_else(|e| e.into_inner()).contains(&monitor.0)
}

fn sink(monitor: u64, sunken: bool) {
    let mut v = SUNK.lock().unwrap_or_else(|e| e.into_inner());
    v.retain(|m| *m != monitor);
    if sunken {
        v.push(monitor);
    }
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
        sunken: sunken_on(monitor),
        tasks: task_facts(monitor),
        zones: vec![],
        shelf: Some(ShelfView { at: ShelfButton::Right, count: 3 }),
        motion: Motion::Workspace { dy: 0.0 },
    }
}

/// Where the model has the windows the Tasks golden lists (the machine's own are frozen out).
fn task_facts(monitor: MonitorId) -> niriwin::model::tasks::Facts {
    use niriwin::model::tasks::{Facts, Placed};
    let at = |id: u64, ws: usize, col: usize| Placed { id: WindowId(id), monitor, ws, col };
    Facts {
        placed: vec![at(101, 0, 0), at(102, 0, 1), at(104, 0, 2), at(103, 1, 0), at(105, 2, 0)],
        focused: Some(WindowId(104)),
        recent: vec![WindowId(104), WindowId(102), WindowId(101), WindowId(103), WindowId(105)],
        current: vec![(monitor, 0)],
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
        night_light: None, ..Default::default()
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
    draw_edges_on(&gpu(), top, side, edge, w, h, monitor, ui, rounding)
}

/// [`draw_edges`] on a device the caller holds (and under its hold of [`ONE`]): a case that draws twice.
#[allow(clippy::too_many_arguments)]
fn draw_edges_on(gpu: &Gpu, top: &str, side: &str, edge: &str, w: i32, h: i32, monitor: u64, ui: f32, rounding: u32) -> Vec<u8> {
    let toml = format!("[shell]\nkind = \"bar\"\n[shell.top]\nstate = \"{top}\"\n[shell.{side}]\n{edge}\n");
    draw_toml_on(gpu, &toml, w, h, monitor, ui, rounding, None)
}

#[allow(clippy::too_many_arguments)]
fn draw_toml_on(gpu: &Gpu, toml: &str, w: i32, h: i32, monitor: u64, ui: f32, rounding: u32, open: Option<u64>) -> Vec<u8> {
    niriwin::shell::bar_data::freeze(bar_data());
    fix_the_world();
    frame::notifs::clear();
    let cfg = Config::parse(toml);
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
    if let Some(item) = open {
        // A widget panel drawn at rest, by its popout item, from the top band's first widget.
        use niriwin::model::{bar_widgets::Zone, drawers::Kind, shell_config::Side};
        frame::open_widget_item_at(monitor, 0, Kind::Popout, Side::Top, Zone::Left, (40.0, 40.0), "", Some(item), 0.0);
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

/// The Tasks widget (spec shell-taskbar, accepted canvas) on a 36 px top band: three programs, one of
/// them with three windows, the focused one in the accent, the others of this workspace on the
/// surface, the one on another workspace plain; then the same with the titles shown.
#[test]
fn the_tasks_widget_on_a_top_band_matches_its_golden() {
    tasks_top("tasks-top-icons", "icon", 1450);
}

#[test]
fn the_tasks_widget_with_titles_on_a_top_band_matches_its_golden() {
    tasks_top("tasks-top-titles", "icon-title", 1451);
}

/// The open panel of the Files group (three windows, last-active first: 102, 101, 103), hung from the
/// band under the widget; the thumbnails are the placeholders (the test's windows are not real).
#[test]
fn the_tasks_group_panel_open_on_a_top_band_matches_its_golden() {
    use niriwin::model::tasks::Eligible;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let m = MonitorId(1458);
    let w = |id: u64, exe: &str, title: &str| Eligible { id: WindowId(id), exe: Some(exe.into()), title: title.into(), minimized: false, monitor: m };
    niriwin::shell::task_windows::freeze(Some(vec![
        w(101, r"C:\x\files.exe", "Downloads"),
        w(102, r"C:\x\files.exe", "Projects"),
        w(103, r"C:\x\files.exe", "Pictures"),
        w(104, r"C:\x\code.exe", "preset.rs - NiriWin"),
        w(105, r"C:\x\mail.exe", "Inbox"),
    ]));
    let toml = "[shell]\nkind = \"bar\"\n[shell.top]\nstate = \"band\"\nthickness = 36\nwidgets = [ { kind = \"tasks\", zone = \"left\", scope = \"all\" } ]\n";
    let item = niriwin::model::bar_widgets::Panel::Group(102).popout_item();
    let px = draw_toml_on(&gpu(), toml, 780, 260, 1458, 1.0, 25, item);
    check("tasks-top-panel", 780, 260, &px, 0, 0).unwrap();
}

fn tasks_top(name: &str, label: &str, monitor: u64) {
    tasks_golden(name, "program", label, monitor, [], 0.0, || {});
}

fn tasks_golden<const N: usize>(name: &str, group: &str, label: &str, monitor: u64, minimized: [u64; N], pulse: f32, live: impl FnOnce()) {
    let (px, _) = tasks_drawn(&gpu(), group, label, monitor, minimized, pulse, live);
    check(name, 700, 36, &px, 0, 0).unwrap();
}

/// The Tasks widget's windows and live facts (the machine's are frozen out) drawn on a 36 px top band,
/// all under the one hold of [`ONE`] so no other case sees them; `live` sets the hook's tables. Returns
/// the picture and whether the bar's frame loop wants more frames after it.
fn tasks_drawn<const N: usize>(gpu: &Gpu, group: &str, label: &str, monitor: u64, minimized: [u64; N], pulse: f32, live: impl FnOnce()) -> (Vec<u8>, bool) {
    let toml = format!(
        "[shell]\nkind = \"bar\"\n[shell.top]\nstate = \"band\"\nthickness = 36\nwidgets = [ {{ kind = \"tasks\", zone = \"left\", scope = \"all\", group = \"{group}\", label = \"{label}\" }} ]\n"
    );
    tasks_toml_drawn(gpu, &toml, (700, 36), monitor, minimized, pulse, live)
}

/// As [`tasks_drawn`], on whatever band `toml` describes, `size` pixels.
fn tasks_toml_drawn<const N: usize>(gpu: &Gpu, toml: &str, size: (i32, i32), monitor: u64, minimized: [u64; N], pulse: f32, live: impl FnOnce()) -> (Vec<u8>, bool) {
    use niriwin::model::tasks::Eligible;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    while niriwin::shell::widgets::preset::step(1.0 / 60.0) {}
    let m = MonitorId(monitor);
    let w = |id: u64, exe: &str, title: &str| Eligible { id: WindowId(id), exe: Some(exe.into()), title: title.into(), minimized: minimized.contains(&id), monitor: m };
    niriwin::shell::task_windows::freeze(Some(vec![
        w(101, r"C:\x\files.exe", "Downloads"),
        w(102, r"C:\x\files.exe", "Projects"),
        w(103, r"C:\x\files.exe", "Pictures"),
        w(104, r"C:\x\code.exe", "preset.rs - NiriWin"),
        w(105, r"C:\x\mail.exe", "Inbox"),
    ]));
    live();
    niriwin::shell::widgets::preset::fix_pulse(Some(pulse));
    let px = draw_toml_on(gpu, toml, size.0, size.1, monitor, 1.0, 25, None);
    let wants_frames = niriwin::shell::widgets::preset::animating();
    niriwin::shell::widgets::preset::fix_pulse(None);
    niriwin::shell::tasks::freeze(vec![], vec![], vec![]);
    (px, wants_frames)
}

/// A solid 32 px badge, premultiplied BGRA.
fn badge() -> niriwin::shell::tasks::Overlay {
    (101, 32, std::sync::Arc::new([0x30u8, 0x25, 0xD9, 0xFF].repeat(32 * 32)))
}

/// Every progress state on a task of its own (the focused one in the on-accent ink; the running one a
/// frame into its sweep); a group shows its most urgent window's.
#[test]
fn the_tasks_progress_bars_match_their_golden() {
    tasks_golden("tasks-progress", "window", "icon", 1452, [], 0.7, || {
        niriwin::shell::tasks::freeze(vec![], vec![(101, 2, 0.62), (102, 8, 0.45), (103, 4, 0.8), (104, 2, 0.62), (105, 1, 0.0)], vec![]);
    });
}

#[test]
fn a_task_group_shows_its_most_urgent_progress_in_its_golden() {
    tasks_golden("tasks-progress-group", "program", "icon", 1453, [], 0.0, || {
        niriwin::shell::tasks::freeze(vec![], vec![(101, 2, 0.2), (103, 4, 0.9), (104, 8, 0.5)], vec![]);
    });
}

/// The flash at the top of its pulse, a badge, a minimized task, a minimized one on another workspace,
/// the focused task and the others' marks.
#[test]
fn the_tasks_flash_badge_and_minimized_match_their_golden() {
    tasks_golden("tasks-flash-badge-min", "window", "icon", 1454, [102, 103], 0.6, || {
        niriwin::shell::tasks::freeze(vec![105], vec![], vec![badge()]);
    });
}

/// A task golden on any band: `edge` and its `thickness`, the widget's own `attrs`, a picture of `size`.
#[allow(clippy::too_many_arguments)]
fn tasks_band_golden(name: &str, edge: &str, thickness: u32, attrs: &str, size: (i32, i32), monitor: u64, pulse: f32, live: impl FnOnce()) {
    // The top edge is a band of default widgets unless it is the one under test.
    let off = if edge == "top" { "" } else { "[shell.top]\nstate = \"off\"\n" };
    let toml = format!("[shell]\nkind = \"bar\"\n{off}[shell.{edge}]\nstate = \"band\"\nthickness = {thickness}\nwidgets = [ {{ kind = \"tasks\", scope = \"all\", {attrs} }} ]\n");
    let (px, _) = tasks_toml_drawn(&gpu(), &toml, size, monitor, [], pulse, live);
    check(name, size.0 as u32, size.1 as u32, &px, 0, 0).unwrap();
}

/// A column: icons stack, a program's window count is a badge on its icon.
#[test]
fn the_tasks_widget_on_a_left_band_stacks_vertically_in_its_golden() {
    tasks_band_golden("tasks-left", "left", 60, "zone = \"left\", group = \"program\"", (60, 300), 1460, 0.0, || {});
}

#[test]
fn the_tasks_progress_ring_matches_its_golden() {
    tasks_band_golden("tasks-progress-ring", "top", 36, "zone = \"left\", group = \"window\", progress = \"ring\"", (700, 36), 1461, 0.7, || {
        niriwin::shell::tasks::freeze(vec![], vec![(101, 2, 0.62), (102, 8, 0.45), (103, 4, 0.8), (104, 2, 0.62), (105, 1, 0.0)], vec![]);
    });
}

/// A crowded zone: titles collapse to icons all at once, then the zone gives "+N" the rest.
const TITLED: &str = "zone = \"left\", group = \"window\", label = \"icon-title\", item-width = 90";

#[test]
fn a_roomy_tasks_zone_keeps_its_titles_in_its_golden() {
    tasks_band_golden("tasks-fit-titles", "top", 36, TITLED, (700, 36), 1462, 0.0, || {});
}

#[test]
fn a_short_tasks_zone_collapses_titles_to_icons_in_its_golden() {
    tasks_band_golden("tasks-fit-collapsed", "top", 36, TITLED, (260, 36), 1463, 0.0, || {});
}

#[test]
fn a_crowded_tasks_zone_shows_plus_n_in_its_golden() {
    tasks_band_golden("tasks-fit-plus-n", "top", 36, TITLED, (100, 36), 1464, 0.0, || {});
}

/// At rest nothing asks for frames; a flashing task or a running bar does.
#[test]
fn nothing_repaints_at_rest_unless_a_task_flashes_or_runs() {
    let gpu = gpu();
    let wants = |monitor: u64, flash: Vec<isize>, progress: Vec<(isize, u8, f32)>| {
        tasks_drawn(&gpu, "window", "icon", monitor, [], 0.1, || niriwin::shell::tasks::freeze(flash, progress, vec![])).1
    };
    assert!(!wants(1455, vec![], vec![(101, 2, 0.5), (102, 8, 0.5)]), "a plain bar is still");
    assert!(wants(1456, vec![105], vec![]), "a flash pulses");
    assert!(wants(1457, vec![], vec![(105, 1, 0.0)]), "an indeterminate bar runs");
}

// ---- the layer icon ----

#[test]
fn the_sunken_layer_icon_on_a_row_matches_its_golden() {
    sink(1400, true);
    amber_edge("bar-bottom-sunken", "bottom", 1600, 120, 36, 1400);
}

#[test]
fn the_sunken_layer_icon_on_a_column_matches_its_golden() {
    sink(1401, true);
    amber_edge("bar-left-sunken", "left", 160, 1000, 48, 1401);
}

/// The swap runs on a toggle and settles; with reduced motion the first frame is the final one.
#[test]
fn the_layer_swap_animates_then_settles_and_reduced_motion_snaps() {
    use niriwin::shell::{motion, widgets::preset};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let draw = |m: u64| {
        use niriwin::model::bar_style::Preset;
        let list: Vec<String> = niriwin::model::bar_widgets::board_layout(Preset::Amber).iter().map(|w| format!("  {},", w.spelled())).collect();
        let edge = format!("state = \"band\"\nthickness = 36\nwidgets = [\n{}\n]\n", list.join("\n"));
        draw_edges_on(&gpu, "off", "bottom", &edge, 1600, 120, m, 1.0, 25);
    };
    // Born raised, at rest; then toggled: the frame loop has work until the spring settles.
    draw(1402);
    sink(1402, true);
    draw(1402);
    assert!(preset::animating(), "the toggle starts the swap (reduced: {})", motion::reduced());
    for _ in 0..120 {
        preset::step(1.0 / 60.0);
    }
    assert!(!preset::animating(), "the swap settles, and at rest nothing repaints");
    // Reduced motion: the toggle's first frame is the final one.
    motion::set_anim_scale(0.0);
    draw(1403);
    sink(1403, true);
    draw(1403);
    let moving = preset::animating();
    motion::set_anim_scale(1.0);
    assert!(!moving, "reduced motion snaps");
}
