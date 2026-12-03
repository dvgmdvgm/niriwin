//! Ghost windows: a window the model keeps pulling back onto the glass, with a size,
//! while no workspace's layout holds it - so no bar, no overview and no verb can reach
//! it, and it shows through every workspace of its monitor.
//!
//! Reproduced from the program's own log: a draft rule in the configurator, still
//! without a single criterion, catches **every** window, and is re-applied live as the
//! user gives it properties one keystroke at a time.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::{Config, Output};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
const ONE: Rect = Rect::new(0.0, 0.0, 2560.0, 1440.0);
const WORK: Rect = Rect::new(0.0, 0.0, 2560.0, 1400.0);
const BOTH: Rect = Rect::new(0.0, 0.0, 5120.0, 1440.0);

fn screen(id: MonitorId, x: f64) -> MonitorDesc {
    MonitorDesc {
        id,
        bounds: Rect::new(x, ONE.y, ONE.w, ONE.h),
        work_area: Rect::new(x, WORK.y, WORK.w, WORK.h),
        scale: 1.0,
        primary: id == MON,
        key: None,
    }
}

fn outputs() -> Vec<Output> {
    vec![
        Output {
            name: r"\\.\DISPLAY1".to_string(),
            id: MON,
            primary: true,
            key: None,
            label: None,
        },
        Output {
            name: r"\\.\DISPLAY2".to_string(),
            id: MON2,
            primary: false,
            key: None,
            label: None,
        },
    ]
}

fn identity(n: u64) -> Identity {
    Identity {
        class: Some(format!("Class{n}")),
        exe: Some(format!(r"C:\apps\app{n}.exe")),
        title: Some(format!("window {n}")),
    }
}

struct Bench {
    layout: Layout,
    clock: u64,
    placed: BTreeMap<WindowId, Target>,
    home: BTreeMap<u64, MonitorId>,
}

impl Bench {
    fn new() -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            clock: 0,
            placed: BTreeMap::new(),
            home: BTreeMap::new(),
        };
        b.feed(DomainEvent::Topology {
            monitors: vec![screen(MON, 0.0), screen(MON2, 2560.0)],
            desktop: BOTH,
            at_ms: 0,
        });
        b
    }

    fn at(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            match i {
                PlacementIntent::Batch(b) => {
                    for e in b.entries() {
                        self.placed.insert(e.id, e.target);
                    }
                }
                PlacementIntent::Release { id } => {
                    self.placed.remove(id);
                }
                _ => {}
            }
        }
        out
    }

    fn observe(&mut self, id: u64, monitor: MonitorId) {
        self.home.insert(id, monitor);
        let at_ms = self.at();
        self.feed(DomainEvent::WindowObserved {
            attrs: WindowAttrs {
                id: WindowId(id),
                readable: true,
                is_window: true,
                is_shell_window: false,
                style: WS_THICKFRAME | WS_CAPTION,
                ex_style: 0,
                has_owner: false,
                visible: true,
                cloaked: false,
                target_elevated: false,
                self_elevated: false,
                identity: identity(id),
            },
            frame: Rect::new(0.0, 100.0, 800.0, 600.0),
            minimized: false,
            monitor,
            at_ms,
        });
    }

    /// The once-a-second rescan: every window read afresh, then the tick.
    fn rescan(&mut self) {
        let all: Vec<(u64, MonitorId)> = self.home.iter().map(|(k, v)| (*k, *v)).collect();
        for (id, m) in all {
            self.observe(id, m);
        }
        let at_ms = self.at();
        self.feed(DomainEvent::Tick { at_ms });
    }

    fn verb(&mut self, action: Action) {
        for modifiers in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let chord = Chord { vk, modifiers };
                if self.layout.bindings().action(chord) == Some(action) {
                    let at_ms = self.at();
                    self.feed(DomainEvent::Key { chord, at_ms });
                    return;
                }
            }
        }
        panic!("{action} is not in the default table");
    }

    fn configure(&mut self, toml: &str) {
        let cfg = Config::parse(toml);
        self.layout.configure(&cfg, &outputs());
    }

    /// **The symptom, as the user sees it**: a window whose last target carries a size
    /// - it stands on the glass - while no workspace's layout holds it.
    fn ghosts(&self) -> Vec<u64> {
        let seats = self.layout.seats();
        self.placed
            .iter()
            .filter(|(_, t)| t.carries_size())
            .map(|(id, _)| id.0)
            .filter(|id| !seats.iter().any(|s| s.window == WindowId(*id)))
            .collect()
    }

    /// The same window seated twice is the other half of the same corruption.
    fn doubles(&self) -> Vec<u64> {
        let mut seen = BTreeMap::new();
        for s in self.layout.seats() {
            *seen.entry(s.window.0).or_insert(0) += 1;
        }
        seen.into_iter().filter(|(_, n)| *n > 1).map(|(w, _)| w).collect()
    }
}

/// The desk the log describes: several windows on several workspaces of the first
/// monitor, a couple on the second.
fn desk() -> Bench {
    let mut b = Bench::new();
    b.configure("");
    for id in 1..=6 {
        b.observe(id, MON);
    }
    b.observe(7, MON2);
    b.observe(8, MON2);
    b.rescan();
    // Spread the first monitor's windows over three workspaces.
    b.verb(Action::MoveColumnToWorkspaceDown);
    b.verb(Action::MoveColumnToWorkspaceDown);
    b.rescan();
    b
}

/// The draft rule, as the configurator applies it live one edit at a time.
const DRAFTS: &[&str] = &[
    "[[window-rule]]\nmatch = {}\n",
    "[[window-rule]]\ndefault-width = \"1/3\"\nmatch = {}\n",
    "[[window-rule]]\ndefault-width = \"5/6\"\nmatch = {}\n",
    "[[window-rule]]\ndefault-width = \"5/6\"\nopen-on-output = '\\\\.\\DISPLAY1'\nmatch = {}\n",
    "[[window-rule]]\ndefault-width = \"5/6\"\nopen-on-output = '\\\\.\\DISPLAY2'\nmatch = {}\n",
    "",
];

/// **The monitors are re-issued** - sleep and wake, a cable, a driver: same screens,
/// same device names, new handles. The model hears it as a topology; the device-name
/// list `open-on-output` resolves against was enumerated at startup.
const MON_B: MonitorId = MonitorId(11);
const MON2_B: MonitorId = MonitorId(12);

#[test]
fn a_rule_naming_an_output_after_the_monitors_were_re_issued_leaves_no_ghost() {
    // Started on the first handles, which is when the device names were enumerated...
    let mut b = Bench::new();
    b.configure("");
    let at_ms = b.at();
    b.feed(DomainEvent::Topology {
        monitors: vec![screen(MON_B, 0.0), screen(MON2_B, 2560.0)],
        desktop: BOTH,
        at_ms,
    });
    // ...and every window of the evening was opened after the re-issue.
    for id in 1..=6 {
        b.observe(id, MON_B);
    }
    b.observe(7, MON2_B);
    b.observe(8, MON2_B);
    b.rescan();
    b.verb(Action::MoveColumnToWorkspaceDown);
    b.verb(Action::MoveColumnToWorkspaceDown);
    b.rescan();
    assert_eq!(b.ghosts(), Vec::<u64>::new(), "the re-issue alone is clean");

    // The configurator hands the model its edited config: no topology rides along.
    let at_ms = b.at();
    b.feed(DomainEvent::Configured {
        config: Box::new(Config::parse(
            "[[window-rule]]\nopen-on-output = '\\\\.\\DISPLAY1'\nmatch = {}\n",
        )),
        at_ms,
    });
    b.rescan();
    let at_ms = b.at();
    b.feed(DomainEvent::Configured {
        config: Box::new(Config::parse("")),
        at_ms,
    });
    b.rescan();
    b.rescan();

    assert_eq!(b.doubles(), Vec::<u64>::new(), "seated twice");
    assert_eq!(
        b.ghosts(),
        Vec::<u64>::new(),
        "on the glass with a size, in no layout"
    );
    let mut seated: Vec<u64> = b.layout.seats().iter().map(|s| s.window.0).collect();
    seated.sort();
    assert_eq!(seated, (1..=8).collect::<Vec<u64>>(), "every window in a layout");
    for s in b.layout.seats() {
        assert!(
            s.monitor == MON_B || s.monitor == MON2_B,
            "window {} seated on monitor {:?}, which is not on the desk",
            s.window.0,
            s.monitor
        );
    }
}

/// The other half: the shell re-reads the device names with every topology, so the
/// rule still reaches the screen it names after a re-issue.
#[test]
fn open_on_output_follows_the_device_name_to_its_re_issued_monitor() {
    let mut b = Bench::new();
    b.configure("[[window-rule]]\nopen-on-output = '\\\\.\\DISPLAY2'\nmatch = {}\n");
    let at_ms = b.at();
    b.feed(DomainEvent::Topology {
        monitors: vec![screen(MON_B, 0.0), screen(MON2_B, 2560.0)],
        desktop: BOTH,
        at_ms,
    });
    b.layout.set_outputs(&[
        Output {
            name: r"\\.\DISPLAY1".to_string(),
            id: MON_B,
            primary: true,
            key: None,
            label: None,
        },
        Output {
            name: r"\\.\DISPLAY2".to_string(),
            id: MON2_B,
            primary: false,
            key: None,
            label: None,
        },
    ]);
    b.observe(1, MON_B);
    b.rescan();
    let seat = b.layout.seats().into_iter().find(|s| s.window == WindowId(1));
    assert_eq!(seat.map(|s| s.monitor), Some(MON2_B));
    assert_eq!(b.ghosts(), Vec::<u64>::new());
}

#[test]
fn a_draft_rule_catching_every_window_leaves_no_window_outside_every_layout() {
    let mut b = desk();
    assert_eq!(b.ghosts(), Vec::<u64>::new(), "the desk starts clean");
    for (i, draft) in DRAFTS.iter().enumerate() {
        b.configure(draft);
        b.rescan();
        b.rescan();
        assert_eq!(b.doubles(), Vec::<u64>::new(), "after draft {i}: seated twice");
        assert_eq!(
            b.ghosts(),
            Vec::<u64>::new(),
            "after draft {i}: on the glass with a size, in no layout"
        );
    }
}
