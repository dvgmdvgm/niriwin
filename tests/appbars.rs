//! Unified-shell ticket 12: every edge that is on is an application bar on its own side, and the
//! thickness asked of the shell is the layout function's reservation. The apply step runs over a
//! fake port; nothing here touches the system.

use niriwin::model::config::Config;
use niriwin::model::ids::MonitorId;
use niriwin::model::shell_config::Side::{self, Bottom, Left, Right, Top};
use niriwin::model::shell_layout::{appbar_wants, layout, Monitor, Rc, Want};
use niriwin::shell::appbars::{Docks, Port};

const BOUNDS: Rc = (2560, 0, 5120, 1440);
const M: MonitorId = MonitorId(7);

fn wants(toml: &str, dpi: u32) -> Vec<Want> {
    appbar_wants(&[(M, BOUNDS, dpi)], &Config::parse(toml).shell_settings(), 1.0)
}

#[derive(Default)]
struct Fake {
    log: Vec<String>,
    /// What the shell answers to every dock: the rect moved down by this much.
    shove: i32,
    /// `(on, log length)` for every time the shell was asked to answer for itself.
    direct: Vec<(bool, usize)>,
}

impl Port for Fake {
    fn open(&mut self, _: MonitorId, side: Side) -> bool {
        self.log.push(format!("open {side:?}"));
        true
    }
    fn dock(&mut self, _: MonitorId, side: Side, want: Rc, thickness: i32) -> Rc {
        self.log.push(format!("dock {side:?} {thickness}"));
        (want.0, want.1 + self.shove, want.2, want.3 + self.shove)
    }
    fn close(&mut self, _: MonitorId, side: Side) {
        self.log.push(format!("close {side:?}"));
    }
    fn direct(&mut self, on: bool) {
        self.direct.push((on, self.log.len()));
    }
}

const EDGES: &str = "[shell]\nkind = \"custom\"\n[shell.left]\nstate = \"band\"\nthickness = 60\n[shell.bottom]\nstate = \"rim\"\n[shell.right]\nstate = \"rim\"\nthickness = 12\n";

#[test]
fn each_side_asks_for_the_layouts_reservation_on_its_own_edge() {
    for dpi in [96, 144] {
        let w = wants(EDGES, dpi);
        let l = layout(&Config::parse(EDGES).shell_settings(), &Monitor::new(2560.0, 1440.0, dpi as f32 / 96.0));
        let sides: Vec<Side> = w.iter().map(|w| w.side).collect();
        assert_eq!(sides, [Left, Right, Bottom], "dpi {dpi}: top is off, and an off side asks for nothing");
        for want in &w {
            assert_eq!(want.thickness, l.reserve[want.side as usize].round() as i32, "{:?} at dpi {dpi}", want.side);
        }
        let by = |s: Side| w.iter().find(|w| w.side == s).unwrap().rect;
        assert_eq!(by(Left), (2560, 0, 2560 + w[0].thickness, 1440));
        assert_eq!(by(Right), (5120 - w[1].thickness, 0, 5120, 1440));
        assert_eq!(by(Bottom), (2560, 1440 - w[2].thickness, 5120, 1440));
    }
}

#[test]
fn the_top_registers_like_every_other_side() {
    let top = "[shell]\nkind = \"custom\"\n[shell.top]\nstate = \"band\"\nthickness = 40\n";
    assert_eq!(wants(top, 96).iter().map(|w| w.side).collect::<Vec<_>>(), [Top]);
    let (mut docks, mut port) = (Docks::default(), Fake { shove: 48, ..Fake::default() });
    docks.apply(&mut port, &wants(top, 96), false);
    assert_eq!(docks.answered(M, Top), Some((2560, 48, 5120, 88)), "the shell's answer moves the band below another bar");
}

#[test]
fn applying_is_quiet_when_nothing_moved_and_per_side_when_something_did() {
    let (mut docks, mut port) = (Docks::default(), Fake::default());
    assert!(docks.apply(&mut port, &wants(EDGES, 96), false));
    assert_eq!(port.log, ["open Left", "dock Left 60", "open Right", "dock Right 12", "open Bottom", "dock Bottom 10"]);

    port.log.clear();
    assert!(!docks.apply(&mut port, &wants(EDGES, 96), false));
    assert!(port.log.is_empty());

    // One thickness changes: that side is docked again, the others are not asked.
    let thicker = EDGES.replace("thickness = 12", "thickness = 20");
    assert!(docks.apply(&mut port, &wants(&thicker, 96), false));
    assert_eq!(port.log, ["dock Right 20"]);

    // One edge turned off: its registration goes, the work area is given back.
    port.log.clear();
    let off = thicker.replace("[shell.bottom]\nstate = \"rim\"", "[shell.bottom]\nstate = \"off\"");
    assert!(docks.apply(&mut port, &wants(&off, 96), false));
    assert_eq!(port.log, ["close Bottom"]);
}

#[test]
fn a_display_change_docks_again_and_a_new_taskbar_registers_again() {
    let (mut docks, mut port) = (Docks::default(), Fake::default());
    let w = wants(EDGES, 96);
    docks.apply(&mut port, &w, false);
    port.log.clear();
    assert!(docks.apply(&mut port, &w, true));
    assert_eq!(port.log, ["dock Left 60", "dock Right 12", "dock Bottom 10"]);
    port.log.clear();
    docks.reset(&mut port);
    assert_eq!(port.log, ["close Left", "close Right", "close Bottom"]);
    port.log.clear();
    docks.apply(&mut port, &w, false);
    assert_eq!(port.log.iter().filter(|l| l.starts_with("open")).count(), 3);
}

#[test]
fn the_shells_answer_is_kept() {
    let (mut docks, mut port) = (Docks::default(), Fake { shove: 48, ..Fake::default() });
    docks.apply(&mut port, &wants(EDGES, 96), false);
    assert_eq!(docks.answered(M, Left), Some((2560, 48, 2620, 1488)));
}

/// Ticket 25: our tray host is a `Shell_TrayWnd` above Explorer's, and `SHAppBarMessage` goes to the
/// first one in the z-order - with a shared-memory handle only Explorer can open. So every system
/// call of a registration is made with Explorer's tray answering, and the host takes its place back.
#[test]
fn every_system_call_is_made_with_explorers_tray_answering_and_a_quiet_pass_asks_nothing() {
    let (mut docks, mut port) = (Docks::default(), Fake::default());
    let w = wants(EDGES, 96);
    docks.apply(&mut port, &w, false);
    assert_eq!(port.direct, [(true, 0), (false, 6)]);
    docks.apply(&mut port, &w, false);
    assert_eq!(port.direct.len(), 2, "nothing asked of the system, nothing handed over");
    docks.reset(&mut port);
    assert_eq!(port.direct[2..], [(true, 6), (false, 9)]);
}

/// Ticket 25: after a sleep or wake the applied work area can be back to what it was; each side
/// is asked again when the work area reaches into what it reserved.
#[test]
fn a_work_area_reaching_into_a_band_is_stale_for_every_side() {
    let (mut docks, mut port) = (Docks::default(), Fake::default());
    let all = EDGES.replace("[shell.bottom]", "[shell.top]
state = \"band\"
thickness = 30
[shell.bottom]");
    docks.apply(&mut port, &wants(&all, 96), false);
    let (l, t, r, b) = (2560 + 60, 30, 5120 - 12, 1440 - 10);
    assert!(!docks.stale(&[(M, (l, t, r, b))]), "a work area inside every band");
    assert!(!docks.stale(&[(M, (l, t, r, b - 48))]), "a taskbar below the rim is not a disagreement");
    for (name, work) in [("left", (l - 1, t, r, b)), ("top", (l, t - 1, r, b)), ("right", (l, t, r + 1, b)), ("bottom", (l, t, r, b + 1))] {
        assert!(docks.stale(&[(M, work)]), "{name}");
    }
    assert!(!docks.stale(&[]), "a monitor that is not there says nothing");
}

/// A shell that answers the redock but leaves the work area reaching into a band (seen live on the
/// main taskbar's monitor): the work area is pulled clear of every band by hand, and only there.
#[test]
fn a_work_area_the_shell_left_in_a_band_is_pulled_clear_of_it() {
    let (mut docks, mut port) = (Docks::default(), Fake::default());
    let all = EDGES.replace("[shell.bottom]", "[shell.top]\nstate = \"band\"\nthickness = 30\n[shell.bottom]");
    docks.apply(&mut port, &wants(&all, 96), false);
    let inside = (2560 + 60, 30, 5120 - 12, 1440 - 10 - 48);
    assert_eq!(docks.clear(M, inside), inside, "a work area inside every band is left alone");
    assert_eq!(docks.clear(M, (2560, 0, 5120, 1392)), (2620, 30, 5108, 1392), "the shell's own taskbar stays out");
    assert_eq!(docks.clear(MonitorId(8), (0, 0, 2560, 1392)), (0, 0, 2560, 1392), "another monitor has no bands here");
}

/// Ticket 26: the Bar layout with a tray widget hung at start. The registrations are held locked
/// across the system calls, and those wait on other threads (the tray host's, Explorer's); the
/// render thread asks where the band stands while it holds the frame's lock the tray host wants.
/// Asking must never wait on the pass in flight.
#[test]
fn where_the_band_stands_is_answered_while_a_system_call_is_in_flight() {
    struct Asking(bool);
    impl Port for Asking {
        fn open(&mut self, m: MonitorId, side: Side) -> bool {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(niriwin::shell::appbars::answered(m, side));
            });
            self.0 = rx.recv_timeout(std::time::Duration::from_millis(500)).is_ok();
            true
        }
        fn dock(&mut self, _: MonitorId, _: Side, want: Rc, _: i32) -> Rc {
            want
        }
        fn close(&mut self, _: MonitorId, _: Side) {}
    }
    let mut port = Asking(false);
    niriwin::shell::appbars::apply_via(&mut port, &wants("", 96));
    niriwin::shell::appbars::deregister_via(&mut port);
    assert!(port.0, "the question waited for the pass that was waiting on its asker");
}
