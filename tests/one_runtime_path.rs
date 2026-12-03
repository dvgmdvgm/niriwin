//! **The shell runs one path** (one-shell ticket 12): nothing on the shell side reads a layout
//! kind, the Focused title and Logo widgets are drawn by the Amber painter and the title reaches its
//! panel. The painter tests need a hardware Direct3D device, as the program does.

use std::sync::Mutex;

use niriwin::model::bar::{pill, BarSnapshot};
use niriwin::model::bar_widgets::{Button, Panel};
use niriwin::model::config::Config;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Motion;
use niriwin::shell::bar_data::{self, Data};
use niriwin::shell::frame::{self, LocalTime};
use niriwin::shell::gpu::Gpu;

#[test]
fn no_shell_code_reads_the_layout_kind() {
    fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, hits);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&p).unwrap();
                for (n, line) in text.lines().enumerate() {
                    let code = line.split("//").next().unwrap_or("");
                    if code.contains("ShellKind") || code.contains("shell.layout") || code.contains("s.layout") || code.contains("cfg.shell ==") {
                        hits.push(format!("{}:{}: {}", p.display(), n + 1, line.trim()));
                    }
                }
            }
        }
    }
    let mut hits = Vec::new();
    walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("shell"), &mut hits);
    assert!(hits.is_empty(), "the shell reads the layout kind:\n{}", hits.join("\n"));
}

static ONE: Mutex<()> = Mutex::new(());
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

/// The `widgets` on `side`, drawn once on a fresh monitor.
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

fn done() {
    frame::set_hosting(false);
    frame::state().settings = frame::Settings::default();
}

#[test]
fn the_focused_title_and_the_logo_are_drawn_and_the_title_reaches_its_panel() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, side) in ["top", "left", "right", "bottom"].into_iter().enumerate() {
        let id = stage(&gpu, 3100 + n as u64, side, "{ kind = \"logo\", zone = \"left\" }, { kind = \"title\", zone = \"center\", open = \"click\" }");
        let rects = niriwin::shell::widgets::preset::widget_rects(id);
        let on_band = |r: &(i32, i32, i32, i32)| match side {
            "top" => r.3 <= T,
            "left" => r.2 <= T && r.1 >= T,
            "right" => r.0 >= W - T && r.1 >= T,
            _ => r.1 >= H - T,
        };
        let by_index = |i: usize| rects.iter().find(|(k, r)| *k == i && on_band(r)).map(|(_, r)| *r).unwrap_or_else(|| panic!("{side}: widget {i} not drawn"));
        for i in [0, 1] {
            let r = by_index(i);
            assert!(r.2 > r.0 && r.3 > r.1, "{side}: widget {i} has a size, {r:?}");
        }
        let r = by_index(1);
        let (x, y) = (((r.0 + r.2) / 2) as f32, ((r.1 + r.3) / 2) as f32);
        assert!(frame::edge_input(id, x, y, Button::Left), "{side}: the title takes the press");
        paint(&gpu, id);
        let st = frame::state();
        let item = st.mons.iter().find(|m| m.id == id).and_then(|m| m.open_widget().map(|w| w.item));
        assert_eq!(item, Some(Panel::ActiveWindow.popout_item()), "{side}: the active-window panel");
    }
    done();
}

#[test]
fn a_widget_for_other_monitors_is_not_drawn_on_this_one_on_any_edge() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, side) in ["top", "left"].into_iter().enumerate() {
        let id = stage(&gpu, 3200 + n as u64, side, "{ kind = \"clock\", zone = \"left\" }, { kind = \"clock\", zone = \"right\", monitors = \"nowhere\" }");
        // The top bar's own widgets are in the list too: only this band's count.
        let drawn: Vec<usize> = niriwin::shell::widgets::preset::widget_rects(id).into_iter().filter(|(_, r)| if side == "top" { r.3 <= T } else { r.2 <= T && r.1 >= T }).map(|(i, _)| i).collect();
        assert!(drawn.contains(&0) && !drawn.contains(&1), "{side}: {drawn:?}");
    }
    done();
}
