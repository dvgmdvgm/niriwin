//! Dormancy on foreign native desktops, at the seam.
//!
//! Ticket 35. Two guarantees are pinned here and neither may be weakened:
//!
//! * **while dormant the model issues zero intents, for every event there is** - it
//!   hears the keyboard and holds the strip, and answers nothing;
//! * **a managed window carried to another native desktop is released with no slot
//!   memory**, and a returning one is a fresh adoption placed by where it is now.
//!
//! No Win32, no sleeping, no private field: the shell's half of this (a marker window
//! whose `DWMWA_CLOAKED` says which desktop is on screen) is one `DesktopChanged` event
//! from here, exactly like every other fact the shell reports.

use std::collections::BTreeMap;

use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::events::{
    Chord, DomainEvent, DragEndCause, MonitorDesc, MouseButton, PointerInput,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{Diagnostic, PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 2560.0, 1440.0);
const WORK: Rect = Rect::new(0.0, 0.0, 2560.0, 1400.0);
const THIRD: f64 = (1.0 / 3.0) * 2560.0;

fn topology() -> DomainEvent {
    DomainEvent::Topology {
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
    }
}

fn attrs(id: u64, cloaked: bool) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style: WS_THICKFRAME | WS_CAPTION,
        ex_style: 0,
        has_owner: false,
        visible: true,
        cloaked,
        target_elevated: false,
        self_elevated: false,
        identity: Default::default(),
    }
}

fn seen(id: u64, x: f64, cloaked: bool, at_ms: u64) -> DomainEvent {
    DomainEvent::WindowObserved {
        attrs: attrs(id, cloaked),
        frame: Rect::new(x, 100.0, 800.0, 600.0),
        minimized: false,
        monitor: MON,
        at_ms,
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
        b.feed(topology());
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

    /// The window arrives where it was asked to.
    fn lands(&mut self, id: u64, at_ms: u64) {
        let id = WindowId(id);
        let frame = match self.placed[&id] {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
        };
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
    }

    /// Three settled columns, born left to right.
    fn three_columns(&mut self) {
        self.feed(seen(1, 0.0, false, 1));
        self.feed(seen(2, 900.0, false, 2));
        self.feed(seen(3, 1800.0, false, 3));
        for id in [1, 2, 3] {
            self.lands(id, 10);
        }
    }

    /// The 1 s rescan of a desktop that already matches the model: every window is
    /// reported exactly where it was last asked to be.
    fn rescan(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let ids: Vec<WindowId> = self.placed.keys().copied().collect();
        let mut out = Vec::new();
        for id in ids {
            let frame = match self.placed[&id] {
                Target::MoveAndSize(r) => r,
                Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
            };
            out.extend(self.feed(DomainEvent::WindowObserved {
                attrs: attrs(id.0, false),
                frame,
                minimized: false,
                monitor: MON,
                at_ms,
            }));
        }
        out.extend(self.feed(DomainEvent::Tick { at_ms }));
        out
    }

    fn x_of(&self, id: u64) -> f64 {
        self.placed[&WindowId(id)].position().0
    }
}

/// Every kind of event the shell can report, once each. The list is exhaustive on
/// purpose: "no intents for any event" is only worth something if `any` means any.
fn every_event(at_ms: u64) -> Vec<DomainEvent> {
    vec![
        topology(),
        seen(1, 42.0, false, at_ms),
        seen(9, 1234.0, false, at_ms),
        DomainEvent::WindowVanished {
            id: WindowId(1),
            at_ms,
        },
        DomainEvent::WindowMoved {
            id: WindowId(1),
            frame: Rect::new(7.0, 7.0, 300.0, 200.0),
            at_ms,
        },
        DomainEvent::MinimizedChanged {
            id: WindowId(2),
            minimized: true,
            at_ms,
        },
        DomainEvent::MinimizedChanged {
            id: WindowId(2),
            minimized: false,
            at_ms,
        },
        DomainEvent::DragStarted {
            id: WindowId(3),
            at_ms,
        },
        DomainEvent::DragEnded {
            id: WindowId(3),
            cause: DragEndCause::MoveSizeEnd,
            drop_point: (2000.0, 400.0),
            at_ms,
        },
        DomainEvent::Key {
            chord: Chord {
                vk: 0x25,
                modifiers: niriwin::model::input::WIN,
            },
            at_ms,
        },
        DomainEvent::FocusObserved {
            id: WindowId(3),
            monitor: MON,
            has_owner: false,
            at_ms,
        },
        DomainEvent::Pointer {
            input: PointerInput::Wheel { shift: false,
                horizontal: false,
                delta: 120,
            },
            at_ms,
        },
        DomainEvent::Pointer {
            input: PointerInput::Button {
                button: MouseButton::Left,
                down: true,
            },
            at_ms,
        },
        DomainEvent::Pointer {
            input: PointerInput::Moved { x: 10.0, y: 10.0 },
            at_ms,
        },
        DomainEvent::Tick { at_ms },
        DomainEvent::Ack {
            id: WindowId(1),
            generation: 1,
            at_ms,
        },
        DomainEvent::BatchOutcome {
            generation: 1,
            failed: vec![WindowId(1)],
            at_ms,
        },
        DomainEvent::CurtainSettled {
            monitor: MON,
            at_ms,
        },
        // Re-asserting the same desktop is not a transition and says nothing either.
        DomainEvent::DesktopChanged { ours: false, at_ms },
    ]
}

#[test]
fn a_dormant_model_answers_every_event_with_nothing() {
    let mut b = Bench::new();
    b.three_columns();

    // The switch itself: one line in the log, and not one placement.
    assert_eq!(
        b.feed(DomainEvent::DesktopChanged {
            ours: false,
            at_ms: 100
        }),
        vec![PlacementIntent::Diagnostic(Diagnostic::Dormant {
            ours: false
        })]
    );

    for (i, event) in every_event(200).into_iter().enumerate() {
        let out = b.feed(event.clone());
        assert!(
            out.is_empty(),
            "event {i} produced intents while dormant: {event:?} -> {out:?}"
        );
    }
}

#[test]
fn the_foreign_desktop_is_untouched_even_by_a_window_born_on_it() {
    let mut b = Bench::new();
    b.three_columns();
    b.feed(DomainEvent::DesktopChanged {
        ours: false,
        at_ms: 100,
    });

    // A window opens on the desktop the user walked to. It is uncloaked - it is on the
    // desktop that is on screen - and it is still not ours to take.
    assert!(b.feed(seen(4, 300.0, false, 200)).is_empty());
    assert!(b.feed(DomainEvent::Tick { at_ms: 600 }).is_empty());
}

#[test]
fn waking_is_a_transition_and_re_asserting_the_desktop_is_not() {
    let mut b = Bench::new();
    b.three_columns();

    assert_eq!(
        b.feed(DomainEvent::DesktopChanged {
            ours: false,
            at_ms: 100
        }),
        vec![PlacementIntent::Diagnostic(Diagnostic::Dormant {
            ours: false
        })]
    );
    assert!(b
        .feed(DomainEvent::DesktopChanged {
            ours: false,
            at_ms: 110
        })
        .is_empty());
    assert_eq!(
        b.feed(DomainEvent::DesktopChanged {
            ours: true,
            at_ms: 200
        }),
        vec![PlacementIntent::Diagnostic(Diagnostic::Dormant {
            ours: true
        })]
    );
    assert!(b
        .feed(DomainEvent::DesktopChanged {
            ours: true,
            at_ms: 210
        })
        .is_empty());
}

#[test]
fn waking_rescan_finds_the_strip_where_it_was_and_adopts_what_appeared() {
    let mut b = Bench::new();
    b.three_columns();
    let before = [b.x_of(1), b.x_of(2), b.x_of(3)];

    b.feed(DomainEvent::DesktopChanged {
        ours: false,
        at_ms: 100,
    });
    // Away: a window opens, another is dragged about. Nothing is recorded.
    b.feed(seen(4, 2000.0, false, 200));
    b.feed(DomainEvent::WindowMoved {
        id: WindowId(2),
        frame: Rect::new(11.0, 11.0, 100.0, 100.0),
        at_ms: 300,
    });
    b.feed(DomainEvent::DesktopChanged {
        ours: true,
        at_ms: 400,
    });

    // The wake is a full rescan: every window reported afresh, where it actually is.
    for id in [1u64, 2, 3] {
        let at = b.placed[&WindowId(id)];
        let (x, _) = at.position();
        b.feed(seen(id, x, false, 500));
    }
    let out = b.feed(seen(4, 2000.0, false, 500));

    // The newcomer is adopted by the normal rules - its own column, at its own place.
    assert!(out.contains(&PlacementIntent::Adopt {
        id: WindowId(4)
    }));
    // The three that were there are exactly where they were left; the fourth column
    // opens to the right of them - past the viewport, so it parks, which is the normal
    // rule and not a special case of waking.
    assert_eq!([b.x_of(1), b.x_of(2), b.x_of(3)], before);
    assert!(
        matches!(b.placed[&WindowId(4)], Target::MoveOnly { x, .. } if x >= DESKTOP.w),
        "the fourth column parks: {:?}",
        b.placed[&WindowId(4)]
    );
}

#[test]
fn a_quiet_desktop_wakes_without_writing_anything() {
    let mut b = Bench::new();
    b.three_columns();
    // The desktop already matches the model.
    assert!(b.rescan(700).is_empty());

    b.feed(DomainEvent::DesktopChanged {
        ours: false,
        at_ms: 800,
    });
    b.feed(DomainEvent::Tick { at_ms: 900 });
    b.feed(DomainEvent::DesktopChanged {
        ours: true,
        at_ms: 1000,
    });

    // Nothing moved while we were away, so the waking rescan finds the strip whole and
    // writes not one placement. Dormancy held the model; it did not drop it.
    assert!(b.rescan(1100).is_empty());
}

#[test]
fn a_window_carried_to_another_desktop_is_released_with_no_slot_memory() {
    let mut b = Bench::new();
    b.three_columns();
    assert_eq!([b.x_of(1), b.x_of(2), b.x_of(3)], [0.0, THIRD, 2.0 * THIRD]);

    // The user drags window 2 onto another native desktop. The shell cloaks it, and the
    // selection predicate drops it for free - not one line of code about desktops.
    let out = b.feed(seen(2, THIRD, true, 100));
    assert!(out.contains(&PlacementIntent::Release {
        id: WindowId(2)
    }));
    // The gap closes at once: no slot is being held for it.
    b.lands(3, 110);
    assert_eq!([b.x_of(1), b.x_of(3)], [0.0, THIRD]);

    // It comes back - somewhere else on the desktop. A fresh adoption, never a
    // resumption: the strip places it by where it is now, not where it used to sit.
    let out = b.feed(seen(2, 2400.0, false, 200));
    assert!(out.contains(&PlacementIntent::Adopt {
        id: WindowId(2)
    }));
    assert_eq!(
        [b.x_of(1), b.x_of(3), b.x_of(2)],
        [0.0, THIRD, 2.0 * THIRD]
    );
}

#[test]
fn a_window_that_left_while_we_slept_is_released_on_waking_and_not_before() {
    let mut b = Bench::new();
    b.three_columns();
    b.feed(DomainEvent::DesktopChanged {
        ours: false,
        at_ms: 100,
    });

    // Cloaked while we are away: heard, and answered with nothing.
    assert!(b.feed(seen(2, THIRD, true, 200)).is_empty());

    b.feed(DomainEvent::DesktopChanged {
        ours: true,
        at_ms: 300,
    });
    // The waking rescan is where it is finally noticed - one release, not a replay of
    // everything that happened while the program was asleep.
    let out = b.feed(seen(2, THIRD, true, 400));
    assert!(out.contains(&PlacementIntent::Release {
        id: WindowId(2)
    }));
}
