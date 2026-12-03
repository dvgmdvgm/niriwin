//! A new window **opens** in its column instead of flying in from where Windows put it
//! (`.scratch/window-opening/spec.md`): domain events in, curtain participants out.

use std::collections::BTreeMap;

use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_EX_TOPMOST, WS_THICKFRAME};
use niriwin::model::events::{DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{Participant, PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1024.0, 1440.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1024.0, 1400.0);
/// Where Windows puts every window of this bench: nowhere near any column.
const BORN_AT: Rect = Rect::new(600.0, 700.0, 300.0, 200.0);

fn attrs(id: u64) -> WindowAttrs {
    WindowAttrs {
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
        identity: Default::default(),
    }
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
}

impl Bench {
    fn new() -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
        };
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc {
                id: MON,
                bounds: DESKTOP,
                work_area: WORK,
                scale: 1.0,
                primary: true,
                key: None,
            }],
            desktop: DESKTOP,
            at_ms: 0,
        });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            if let PlacementIntent::Batch(b) = i {
                for e in b.entries() {
                    self.placed.insert(e.id, e.target);
                }
            }
        }
        out
    }

    fn born(&mut self, id: u64, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: BORN_AT,
            minimized: false,
            monitor: MON,
            at_ms,
        })
    }

    /// The first tick: the startup pass is over and the desktop has been seen whole.
    fn gate(&mut self, at_ms: u64) {
        self.feed(DomainEvent::Tick { at_ms });
    }

    /// Everything arrives where it was asked to, every curtain comes down.
    fn settle(&mut self, at_ms: u64) {
        let ids: Vec<WindowId> = self.placed.keys().copied().collect();
        for id in ids {
            if let Target::MoveAndSize(frame) = self.placed[&id] {
                self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
            }
        }
        self.feed(DomainEvent::CurtainSettled { monitor: MON, at_ms });
        for id in self.placed.keys().copied().collect::<Vec<_>>() {
            if let Target::MoveAndSize(frame) = self.placed[&id] {
                self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
            }
        }
    }

    fn column(&self, id: u64) -> Rect {
        match self.placed[&WindowId(id)] {
            Target::MoveAndSize(r) => r,
            t => panic!("window {id} is not in a column: {t:?}"),
        }
    }
}

fn participants(out: &[PlacementIntent]) -> Vec<Participant> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::RaiseCurtain { participants, .. } => Some(participants.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn who(out: &[PlacementIntent], id: u64) -> Participant {
    participants(out)
        .into_iter()
        .find(|p| p.id == WindowId(id))
        .unwrap_or_else(|| panic!("window {id} is no participant: {out:?}"))
}

fn centre(r: Rect) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

#[test]
fn a_window_adopted_after_the_gate_opens_in_its_column() {
    let mut b = Bench::new();
    b.born(1, 0);
    b.gate(100);
    b.settle(200);

    let out = b.born(2, 1_000);
    let p = who(&out, 2);
    assert!(p.opening, "a newcomer opens: {p:?}");
    assert_eq!(p.to, b.column(2), "it opens on its own column");
    assert!(
        p.from.w < p.to.w && p.from.h < p.to.h,
        "it grows into the column, from a smaller picture: {p:?}"
    );
    let (fc, tc) = (centre(p.from), centre(p.to));
    assert!(
        (fc.0 - tc.0).abs() < 0.5 && (fc.1 - tc.1).abs() < 0.5,
        "it grows about the column's centre, not from where Windows put it: {p:?}"
    );
    assert!(!who(&out, 1).opening, "the neighbour makes room, it does not open");
}

#[test]
fn the_takeover_before_the_gate_still_flies_in_from_where_the_window_was() {
    let mut b = Bench::new();
    let out = b.born(1, 0);
    let p = who(&out, 1);
    assert!(!p.opening, "startup adoption is the takeover, not an opening: {p:?}");
    assert_eq!(p.from, BORN_AT, "it flies from where it stood");
}

#[test]
fn a_window_opens_once_and_later_passes_move_it_like_any_other() {
    let mut b = Bench::new();
    b.born(1, 0);
    b.gate(100);
    b.settle(200);
    b.born(2, 1_000);
    b.settle(1_100);

    let out = b.born(3, 2_000);
    assert!(who(&out, 3).opening);
    assert!(
        participants(&out).iter().filter(|p| p.opening).count() == 1,
        "only the newcomer opens: {out:?}"
    );
}

#[test]
fn a_window_coming_back_from_minimized_does_not_open() {
    let mut b = Bench::new();
    b.born(1, 0);
    b.gate(100);
    b.born(2, 150);
    b.settle(200);
    b.feed(DomainEvent::MinimizedChanged { id: WindowId(2), minimized: true, at_ms: 1_000 });
    b.settle(1_100);

    let out = b.feed(DomainEvent::MinimizedChanged { id: WindowId(2), minimized: false, at_ms: 2_000 });
    assert!(!who(&out, 2).opening, "an un-minimized window is not new: {out:?}");
}

#[test]
fn a_window_released_and_adopted_again_opens_again() {
    let mut b = Bench::new();
    b.born(1, 0);
    b.gate(100);
    b.born(2, 150);
    b.settle(200);
    b.feed(DomainEvent::WindowVanished { id: WindowId(2), at_ms: 1_000 });
    b.placed.remove(&WindowId(2));
    b.settle(1_100);

    let out = b.born(2, 2_000);
    assert!(who(&out, 2).opening, "the same window coming back is a fresh adoption");
}

#[test]
fn a_floating_newcomer_appears_where_it_is() {
    let mut b = Bench::new();
    b.born(1, 0);
    b.gate(100);
    b.settle(200);

    // Topmost goes to the floating layer, as in `tests/floating.rs`.
    let mut dialog = attrs(2);
    dialog.ex_style = WS_EX_TOPMOST;
    let out = b.feed(DomainEvent::WindowObserved {
        attrs: dialog,
        frame: BORN_AT,
        minimized: false,
        monitor: MON,
        at_ms: 1_000,
    });
    assert!(!b.placed.contains_key(&WindowId(2)), "a float is not placed at all: {out:?}");
    assert!(participants(&out).iter().all(|p| !p.opening), "{out:?}");
}
