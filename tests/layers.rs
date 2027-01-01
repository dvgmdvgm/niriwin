//! **What lies over what** (ADR 0027): one ladder of tiers for the program's own windows, asked of by everyone.

use std::path::Path;

use niriwin::model::drawers::{Drawers, Kind, Why};
use niriwin::shell::curtain::strip_cut;
use niriwin::shell::overlay::{self, Brush};
use niriwin::shell::zorder::{self, lowest_over, Tier};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{DefWindowProcW, DestroyWindow, GetWindow, GW_HWNDNEXT, SWP_SHOWWINDOW};

const DESK: (i32, i32, i32, i32) = (0, 0, 2560, 1440);
const BAND: (i32, i32, i32, i32) = (10, 50, 850, 30);

#[test]
fn a_strip_goes_under_the_shell_and_a_menu_over_it() {
    let band = [(1, Tier::Menu, (600, 40, 200, 300)), (2, Tier::Shell, DESK), (3, Tier::Curtain, DESK)];
    assert_eq!(lowest_over(&band, 9, Tier::Strip, BAND), Some(2), "right under the shell, over the curtain");
    assert_eq!(lowest_over(&band, 9, Tier::Overview, DESK), Some(2));
    assert_eq!(lowest_over(&band, 2, Tier::Shell, DESK), Some(1), "the shell itself stays under an open menu");
    assert_eq!(lowest_over(&band, 1, Tier::Menu, BAND), None, "nothing is over a menu");
}

#[test]
fn a_window_on_the_other_monitor_is_not_in_the_way() {
    let band = [(1, Tier::Shell, DESK), (2, Tier::Shell, (2560, 0, 2560, 1440))];
    assert_eq!(lowest_over(&band, 9, Tier::Strip, BAND), Some(1), "the lower one is the neighbour's");
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

/// On real windows, off every monitor: whoever comes last, the order is the ladder's.
#[test]
fn the_ladder_holds_whatever_was_raised_last() {
    let at = (-31_000, -31_000, 8, 8);
    let make = |tier| {
        let h = overlay::open(w!("NiriWinTestLayer"), w!("layer"), Some(proc), Brush::None, overlay::EX_CATCHING, at).expect("a window");
        zorder::put(h, tier, Some(at), SWP_SHOWWINDOW);
        h
    };
    let (menu, strip, shell, curtain) = (make(Tier::Menu), make(Tier::Strip), make(Tier::Shell), make(Tier::Curtain));
    let over = |a: HWND, b: HWND| {
        let mut cur = Some(a);
        while let Some(h) = cur {
            if h == b {
                return true;
            }
            cur = unsafe { GetWindow(h, GW_HWNDNEXT) }.ok();
        }
        false
    };
    for last in [(strip, Tier::Strip), (curtain, Tier::Curtain), (shell, Tier::Shell), (menu, Tier::Menu), (strip, Tier::Strip)] {
        zorder::put(last.0, last.1, None, Default::default());
        assert!(over(menu, shell) && over(shell, strip) && over(strip, curtain), "after {:?} was raised", last.1);
    }
    for h in [menu, strip, shell, curtain] {
        let _ = unsafe { DestroyWindow(h) };
    }
}

/// `HWND_TOPMOST` by hand is "over everything of ours too". Only these may say it: the ladder, the user's own pin, and
/// what gives Explorer's windows their bit back.
#[test]
fn nobody_goes_to_the_top_by_hand() {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() { walk(&p, out) } else if p.extension().is_some_and(|x| x == "rs") { out.push(p) }
        }
    }
    let mut files = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
    for f in files {
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        if !["zorder.rs", "place.rs", "seam.rs", "taskbar.rs", "tray_host.rs"].contains(&name.as_str()) {
            assert!(!std::fs::read_to_string(&f).unwrap().contains("Some(HWND_TOPMOST)"), "{name}: say its `zorder::Tier`");
        }
    }
}

#[test]
fn a_float_crossing_a_strip_in_flight_cuts_it() {
    assert_eq!(strip_cut((0, 400), &[], (400, 24)), None, "nothing over it: whole");
    assert_eq!(strip_cut((0, 400), &[(100, 0, 220, 24)], (400, 24)), Some(((0, 400), vec![(100, 0, 220, 24)])));
}

#[test]
fn a_drawer_that_comes_out_says_so_once() {
    let mut d = Drawers::new(1.0);
    d.open(Kind::Dashboard, Why::Asked { visited: false }, 0.0);
    assert!(std::mem::take(&mut d.came));
    d.open(Kind::Dashboard, Why::Asked { visited: false }, 10.0);
    assert!(!d.came, "it was out already");
}
