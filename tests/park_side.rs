//! A parked window stays beside its own monitor, at the layout seam: events in,
//! placement targets out. One test per monitor arrangement; each parks a column, a
//! hidden tab and a float of the home monitor and looks at where they went.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{Bindings, WIN, VK_OEM_COMMA, VK_RIGHT, VK_W};
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::{Layout, Seat};
use niriwin::model::width::{AssignedWidth, WidthPreset};

const SETTLED: u64 = 1_000;

fn mon(i: u64, x: f64, y: f64, w: f64, h: f64) -> MonitorDesc {
    let b = Rect::new(x, y, w, h);
    MonitorDesc {
        id: MonitorId(i),
        bounds: b,
        work_area: b,
        scale: 1.0,
        primary: i == 1,
        key: None,
    }
}

fn desktop_of(ms: &[MonitorDesc]) -> Rect {
    let l = ms.iter().map(|m| m.bounds.x).fold(f64::MAX, f64::min);
    let t = ms.iter().map(|m| m.bounds.y).fold(f64::MAX, f64::min);
    let r = ms.iter().map(|m| m.bounds.right()).fold(f64::MIN, f64::max);
    let b = ms.iter().map(|m| m.bounds.bottom()).fold(f64::MIN, f64::max);
    Rect::from_edges(l, t, r, b)
}

fn attrs(id: u64, style: u32) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style,
        ex_style: 0,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: Default::default(),
    }
}

/// Squared distance from a point to a rectangle.
fn dist2(px: f64, py: f64, r: Rect) -> f64 {
    let dx = (r.x - px).max(0.0).max(px - r.right());
    let dy = (r.y - py).max(0.0).max(py - r.bottom());
    dx * dx + dy * dy
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
}

impl Bench {
    fn feed(&mut self, event: DomainEvent) {
        for i in self.layout.handle(&event) {
            if let PlacementIntent::Batch(b) = i {
                for e in b.entries() {
                    self.placed.insert(e.id, e.target);
                }
            }
        }
    }

    fn press_chord(&mut self, chord: Chord, at_ms: u64) {
        self.feed(DomainEvent::Key { chord, at_ms });
    }

    fn press(&mut self, action: Action, at_ms: u64) {
        let bindings = Bindings::new();
        for m in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let chord = Chord { vk, modifiers: m };
                if bindings.action(chord) == Some(action) {
                    return self.press_chord(chord, at_ms);
                }
            }
        }
        panic!("{action} is not in the default table");
    }

    fn focus(&mut self, id: u64, home: MonitorId, at_ms: u64) {
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: home,
            has_owner: false,
            at_ms,
        });
    }

    fn lands(&mut self) {
        let ids: Vec<WindowId> = self.placed.keys().copied().collect();
        for id in ids {
            if let Target::MoveAndSize(frame) = self.placed[&id] {
                self.feed(DomainEvent::WindowMoved {
                    id,
                    frame,
                    at_ms: 20,
                });
            }
        }
    }
}

/// Parks a column, a hidden tab and a float of `home`, and checks where they went.
fn check(monitors: Vec<MonitorDesc>, home_ix: usize, nearest_is_home: bool) {
    let desktop = desktop_of(&monitors);
    let home = monitors[home_ix].bounds;
    let hid = monitors[home_ix].id;
    let mut b = Bench {
        layout: Layout::new(64),
        placed: BTreeMap::new(),
    };
    b.feed(DomainEvent::Topology {
        monitors: monitors.clone(),
        desktop,
        at_ms: 0,
    });
    // Two columns pulled into one tabbed column (one visible tab, one hidden), and a float.
    for id in [1u64, 2] {
        b.feed(DomainEvent::WindowObserved {
            attrs: attrs(id, WS_THICKFRAME | WS_CAPTION),
            frame: Rect::new(home.x + 100.0 + id as f64 * 10.0, home.y + 100.0, 300.0, 300.0),
            minimized: false,
            monitor: hid,
            at_ms: id,
        });
    }
    b.feed(DomainEvent::WindowObserved {
        attrs: attrs(9, WS_CAPTION),
        frame: Rect::new(home.x + 100.0, home.y + 100.0, 800.0, 600.0),
        minimized: false,
        monitor: hid,
        at_ms: 5,
    });
    b.focus(1, hid, 100);
    // Window 2 steps in under window 1 (`Win+Right`, then `Win+,`).
    b.press_chord(Chord { vk: VK_RIGHT, modifiers: WIN }, 101);
    b.press_chord(Chord { vk: VK_OEM_COMMA, modifiers: WIN }, 101);
    b.press_chord(Chord { vk: VK_W, modifiers: WIN }, 102);
    b.lands();
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    b.focus(1, hid, SETTLED);

    let (visible, hidden) = match (b.placed.get(&WindowId(1)), b.placed.get(&WindowId(2))) {
        (Some(Target::MoveAndSize(_)), _) => (1, 2),
        _ => (2, 1),
    };
    let Target::MoveAndSize(col) = b.placed[&WindowId(visible)] else {
        panic!("one tab must be shown");
    };
    let size_of = |id: u64| if id == 9 { (800.0, 600.0) } else { (col.w, col.h) };

    let verify = |b: &Bench, ids: &[u64], what: &str| {
        for &id in ids {
            let Target::MoveOnly { x, y } = b.placed[&WindowId(id)] else {
                panic!("{what}: window {id} must be parked, got {:?}", b.placed[&WindowId(id)]);
            };
            let (w, h) = size_of(id);
            let r = Rect::new(x, y, w, h);
            assert!(!r.intersects(&desktop), "{what}: window {id} at {r:?} touches {desktop:?}");
            if nearest_is_home {
                let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                for m in &monitors {
                    if m.id != hid {
                        assert!(
                            dist2(cx, cy, home) < dist2(cx, cy, m.bounds),
                            "{what}: window {id} at {r:?} is nearer {:?} than home {home:?}",
                            m.bounds
                        );
                    }
                }
            }
        }
    };
    verify(&b, &[hidden], "hidden tab");

    b.press(Action::FocusWorkspace(1), SETTLED + 1);
    verify(&b, &[visible, hidden, 9], "hidden workspace");
}

fn m(i: u64, x: f64, y: f64) -> MonitorDesc {
    mon(i, x, y, 1920.0, 1080.0)
}

#[test]
fn pair_left_home_parks_left() {
    check(vec![m(1, 0.0, 0.0), m(2, 1920.0, 0.0)], 0, true);
}

#[test]
fn pair_right_home_parks_right() {
    check(vec![m(1, 0.0, 0.0), m(2, 1920.0, 0.0)], 1, true);
}

#[test]
fn row_of_three_middle_parks_above_or_below() {
    check(vec![m(1, 0.0, 0.0), m(2, 1920.0, 0.0), m(3, 3840.0, 0.0)], 1, true);
}

#[test]
fn equal_width_stack_parks_sideways_nearest_is_home() {
    check(vec![m(1, 0.0, 0.0), m(2, 0.0, 1080.0)], 0, true);
    check(vec![m(1, 0.0, 0.0), m(2, 0.0, 1080.0)], 1, true);
}

#[test]
fn offset_monitors_of_different_heights() {
    let ms = vec![mon(1, 0.0, 0.0, 1920.0, 1080.0), mon(2, 1920.0, 400.0, 2560.0, 1440.0)];
    check(ms.clone(), 0, true);
    check(ms, 1, true);
}

#[test]
fn centre_of_a_3x3_grid_parks_off_the_desktop() {
    let mut ms = Vec::new();
    for r in 0..3u64 {
        for c in 0..3u64 {
            ms.push(m(r * 3 + c + 1, c as f64 * 1920.0, r as f64 * 1080.0));
        }
    }
    check(ms, 4, false);
}

#[test]
fn window_wider_than_home_still_parks_nearest_home() {
    let ms = [m(1, 0.0, 0.0), m(2, 1920.0, 0.0), m(3, 3840.0, 0.0)];
    let desktop = desktop_of(&ms);
    let (x, y) = niriwin::model::presence::park_point(desktop, ms[1].bounds, Rect::new(2000.0, 100.0, 5000.0, 600.0));
    let r = Rect::new(x, y, 5000.0, 600.0);
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    for o in [ms[0].bounds, ms[2].bounds] {
        assert!(dist2(cx, cy, ms[1].bounds) < dist2(cx, cy, o), "{r:?} is nearer {o:?} than home");
    }
}

/// A column scrolled wholly past the internal seam parks off the desktop. It used to be
/// clipped to the area first, to a negative width, and parking it "left" by that width
/// put it back on its own monitor's left edge.
#[test]
fn column_wholly_past_the_seam_parks_off_the_desktop() {
    let monitors = vec![m(1, 0.0, 0.0), m(2, 1920.0, 0.0)];
    let desktop = desktop_of(&monitors);
    let mut b = Bench {
        layout: Layout::new(64),
        placed: BTreeMap::new(),
    };
    b.feed(DomainEvent::Topology {
        monitors: monitors.clone(),
        desktop,
        at_ms: 0,
    });
    for id in 1u64..=4 {
        b.feed(DomainEvent::WindowObserved {
            attrs: attrs(id, WS_THICKFRAME | WS_CAPTION),
            frame: Rect::new(100.0, 100.0, 300.0, 300.0),
            minimized: false,
            monitor: MonitorId(1),
            at_ms: id,
        });
        b.focus(id, MonitorId(1), id * 10);
    }
    b.lands();
    b.press(Action::FocusColumnFirst, 100);
    b.lands();
    b.feed(DomainEvent::Tick { at_ms: SETTLED });

    let mut parked = 0;
    for (id, t) in &b.placed {
        if let Target::MoveOnly { x, y } = *t {
            parked += 1;
            // Every column here is a third of 1920 wide.
            let r = Rect::new(x, y, 640.0, 1080.0);
            assert!(!r.intersects(&desktop), "window {id:?} parked at {r:?}, on {desktop:?}");
        }
    }
    assert!(parked > 0, "a column must be scrolled out: {:?}", b.placed);
}

/// A restart onto workspace 1 with two half-width columns left on workspace 4, one of them
/// still standing at the full width it had while it was alone. A parked window is given no
/// size, so parking it by its column's half left the other half of it on the desktop.
#[test]
fn a_window_wider_than_its_column_parks_off_the_desktop_whole() {
    let monitors = vec![m(1, 0.0, 0.0), m(2, 1920.0, 0.0)];
    let desktop = desktop_of(&monitors);
    let mut b = Bench {
        layout: Layout::new(64),
        placed: BTreeMap::new(),
    };
    let seat = |id: u64, column: usize| Seat {
        window: WindowId(id),
        monitor: MonitorId(1),
        workspace: 3,
        column,
        entry_x: column as f64,
        width: Some(AssignedWidth::Preset(WidthPreset::Half)),
        exe: None,
        fullscreen: false,
    };
    b.layout.seed_handoff(vec![seat(1, 0), seat(2, 1)], Vec::new(), vec![(MonitorId(1), 0)]);
    b.feed(DomainEvent::Topology { monitors, desktop, at_ms: 0 });
    let real = [(1, Rect::new(24.0, 24.0, 1900.0, 1080.0)), (2, Rect::new(24.0, 24.0, 960.0, 1080.0))];
    for (id, frame) in real {
        b.feed(DomainEvent::WindowObserved {
            attrs: attrs(id, WS_THICKFRAME | WS_CAPTION),
            frame,
            minimized: false,
            monitor: MonitorId(1),
            at_ms: id,
        });
    }

    for (id, frame) in real {
        let Target::MoveOnly { x, y } = b.placed[&WindowId(id)] else {
            panic!("window {id} must be parked, got {:?}", b.placed[&WindowId(id)]);
        };
        let r = Rect::new(x, y, frame.w, frame.h);
        assert!(!r.intersects(&desktop), "window {id} parked at {r:?}, on {desktop:?}");
    }
}
