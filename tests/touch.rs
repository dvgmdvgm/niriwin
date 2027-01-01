//! **The pointer on a program's icon** (owner, 2027-01-01): a skin answers in its own matter. No square is laid
//! round the icon, and the icon keeps its program's colours on any ground.

use niriwin::model::bar::{pill, BarSnapshot};
use niriwin::model::config::Config;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Motion;
use niriwin::model::skin::SKINS;
use niriwin::shell::frame::{self, Mon};
use niriwin::shell::gpu::Gpu;
use niriwin::shell::widgets::{self, preset};
use niriwin::shell::bar;

use crate::PROGRAM as ONE;

const M: MonitorId = MonitorId(78_100);
const W: usize = 500;
const H: usize = 76;

#[test]
fn a_touched_icon_stands_out_and_no_square_is_drawn_round_it() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    niriwin::shell::icon_font::resolve().expect("an icon font");
    let gpu = Gpu::create(&std::env::temp_dir()).expect("a hardware Direct3D device");
    let app = |n: &str| Some(format!("C:\\Windows\\{n}"));
    for skin in SKINS {
        let mut cfg = Config::parse("[[shell.widgets]]\nkind = \"workspaces\"\nzone = \"left\"\n");
        cfg.frame.skin = skin;
        bar::configure(&cfg);
        frame::set_hosting(true);
        {
            let mut st = frame::state();
            st.settings = frame::Settings { skin, shell: cfg.worn(), ..Default::default() };
            (st.mons, st.snaps) = (vec![], vec![]);
            let mut m = Mon::offscreen(M, W as i32, H as i32, 1.5);
            m.drawers.apply_shell(&st.settings.shell);
            st.mons.push(m);
        }
        preset::forget_motion(M);
        let on = [vec![(WindowId(1), vec![app("explorer.exe")])], vec![(WindowId(2), vec![app("explorer.exe")]), (WindowId(3), vec![app("regedit.exe")])]];
        let pills = on.iter().enumerate().map(|(i, w)| pill(format!("{}", i + 1), i == 0, w)).collect();
        bar::show(BarSnapshot { monitor: M, pills, floats: vec![], sunken: false, zones: vec![], shelf: None, tasks: Default::default(), motion: Motion::Workspace { dy: 0.0 } });
        // Glass's writing alone: what the shader makes of the desktop is not this test's.
        let draw = || if skin.own() { frame::own_offscreen(&gpu.kit, M, 1e6).expect("a frame").0 } else { gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, M, 1e6)).expect("a frame") };
        let rest = || (0..30).for_each(|_| {
            preset::step(0.05);
            draw();
        });
        for window in [WindowId(1), WindowId(2)] {
            frame::pointer(M, None);
            rest();
            let before = draw();
            let (x, y) = preset::column_at(M, window).expect("an icon");
            frame::pointer(M, Some((x, y)));
            rest();
            let after = draw();
            let same = |dx: f32, dy: f32| {
                let i = ((y + dy) as usize * W + (x + dx) as usize) * 4;
                before[i..i + 4] == after[i..i + 4]
            };
            assert_ne!(before, after, "{skin:?}: {window:?} answers");
            // The old square filled its whole cell, corners and all: 30 px wide, as high as the pill.
            let corners = [(-14.0, -17.0), (14.0, -17.0), (-14.0, 16.0), (14.0, 16.0)];
            assert!(corners.iter().any(|(dx, dy)| same(*dx, *dy)), "{skin:?}: a slab is laid under {window:?}");
        }
    }
    bar::configure(&Config::default());
    let mut st = frame::state();
    st.settings = frame::Settings::default();
    (st.mons, st.snaps) = (vec![], vec![]);
}

#[test]
fn a_programs_icon_has_one_look_on_ink_and_on_paper() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = Gpu::create(&std::env::temp_dir()).expect("a hardware Direct3D device");
    let on = |ink: u32| {
        gpu.kit.offscreen(32, 32, |kit| widgets::program_icon(kit, 32.0 / 19.0, Some("C:\\Windows\\System32\\cmd.exe"), niriwin::model::frame::Box2::new(0.0, 0.0, 32.0, 32.0), ink)).expect("a picture")
    };
    assert!(on(0xFF_FF_FF) == on(0x1B_13_0D), "black on paper is not drawn again in ink");
}
