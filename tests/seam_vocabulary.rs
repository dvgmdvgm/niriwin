//! The seam, as vocabulary: every domain event and every placement intent named in
//! Testing Decisions exists and compiles, and the one rule a batch carries in its
//! shape - the parking/unparking order - holds.
//!
//! Nothing here produces intents yet; later tickets do. This test is what stops the
//! vocabulary from quietly losing a case between now and then.

use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::bar::{BarSnapshot, Pill, Pip};
use niriwin::model::config::Config;
use niriwin::model::events::{
    Chord, DomainEvent, DragEndCause, MonitorDesc, MouseButton, PointerInput,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{
    BatchEntry, Diagnostic, Motion, OverlayHint, Participant, PlacementBatch, PlacementIntent,
    Target,
};
use niriwin::model::predicate::RefusalReason;

fn a_window(id: u64) -> WindowAttrs {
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
        // **Identity travels on the record** (ticket 20) - the one field the v1 spec
        // legalises on this type. The shell was already reading all three parts on
        // every event to write its log line; now the log line is derived from this.
        identity: Identity {
            class: Some("Notepad".to_string()),
            exe: Some(r"C:\Windows\System32\notepad.exe".to_string()),
            title: Some("untitled".to_string()),
        },
    }
}

const R: Rect = Rect::new(0.0, 0.0, 640.0, 1040.0);
const MON: MonitorId = MonitorId(1);

#[test]
fn the_window_attribute_record_carries_identity() {
    // Three fields, and `None` is "could not be read" rather than "empty": a negation
    // tested against a field nobody could read must not match, and only this difference
    // makes that expressible.
    let a = a_window(1);
    assert_eq!(a.identity.class.as_deref(), Some("Notepad"));
    assert_eq!(
        a.identity.exe.as_deref(),
        Some(r"C:\Windows\System32\notepad.exe"),
        "the full path, never the file name"
    );
    assert_eq!(a.identity.title.as_deref(), Some("untitled"));

    let blind = Identity::default();
    assert_eq!((blind.class, blind.exe, blind.title), (None, None, None));
}

#[test]
fn every_event_the_shell_can_report_exists_and_carries_a_timestamp() {
    let events = vec![
        DomainEvent::WindowObserved {
            attrs: a_window(1),
            frame: R,
            minimized: false,
            monitor: MON,
            at_ms: 1,
        },
        DomainEvent::WindowVanished {
            id: WindowId(1),
            at_ms: 2,
        },
        DomainEvent::WindowMoved {
            id: WindowId(1),
            frame: R,
            at_ms: 3,
        },
        DomainEvent::MinimizedChanged {
            id: WindowId(1),
            minimized: true,
            at_ms: 4,
        },
        DomainEvent::DragStarted {
            id: WindowId(1),
            at_ms: 5,
        },
        DomainEvent::DragEnded {
            id: WindowId(1),
            cause: DragEndCause::MoveSizeEnd,
            drop_point: (100.0, 200.0),
            at_ms: 6,
        },
        DomainEvent::Key {
            chord: Chord {
                vk: 0x27,
                modifiers: 0b1000,
            },
            at_ms: 7,
        },
        DomainEvent::Pointer {
            input: PointerInput::Wheel { shift: false,
                horizontal: true,
                delta: 120,
            },
            at_ms: 8,
        },
        DomainEvent::Topology {
            monitors: vec![MonitorDesc {
                id: MON,
                bounds: Rect::new(0.0, 0.0, 1920.0, 1080.0),
                work_area: Rect::new(0.0, 0.0, 1920.0, 1040.0),
                scale: 1.0,
                primary: true,
                key: None,
            }],
            desktop: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            at_ms: 9,
        },
        DomainEvent::DesktopChanged {
            ours: false,
            at_ms: 10,
        },
        DomainEvent::Tick { at_ms: 11 },
        DomainEvent::Ack {
            id: WindowId(1),
            generation: 3,
            at_ms: 12,
        },
        DomainEvent::BatchOutcome {
            generation: 3,
            failed: vec![WindowId(9)],
            at_ms: 13,
        },
        DomainEvent::CurtainSettled {
            monitor: MON,
            at_ms: 14,
        },
        // Reality authors who holds the foreground; the model authors what "the column
        // to the left" is counted from.
        DomainEvent::FocusObserved {
            id: WindowId(1),
            monitor: MON,
            has_owner: false,
            at_ms: 15,
        },
        // **A whole `Config` value applied as one event** (ticket 41) - the same value the
        // shell reads at startup. The configurator's live application is this variant and
        // nothing else: there is no second, per-key settings vocabulary beside the schema,
        // which is what keeps "adding a variant is the whole cost" true of it.
        DomainEvent::Configured {
            config: Box::new(Config::default()),
            at_ms: 16,
        },
    ];

    // Time enters the model only as a payload, and every single event carries it.
    for (i, e) in events.iter().enumerate() {
        assert_eq!(e.at_ms(), i as u64 + 1, "{e:?}");
    }
}

#[test]
fn the_drag_frame_latch_has_exactly_four_closing_conditions() {
    let causes = [
        DragEndCause::MoveSizeEnd,
        DragEndCause::ButtonUp,
        DragEndCause::WindowGone,
        DragEndCause::Timeout,
    ];
    // A frame that never closed would freeze a window's geometry forever, so each of
    // these must stay expressible.
    assert_eq!(causes.len(), 4);
    for c in causes {
        assert!(matches!(
            DomainEvent::DragEnded {
                id: WindowId(1),
                cause: c,
                drop_point: (0.0, 0.0),
                at_ms: 0,
            },
            DomainEvent::DragEnded { .. }
        ));
    }
}

#[test]
fn a_precision_touchpad_and_a_notched_wheel_are_told_apart_by_magnitude() {
    // Issue 12: 1 versus 120 is the only signal, so both numbers travel unrounded.
    let inputs = [
        PointerInput::Wheel { shift: false,
            horizontal: false,
            delta: 120,
        },
        PointerInput::Wheel { shift: false,
            horizontal: false,
            delta: 1,
        },
        PointerInput::Button {
            button: MouseButton::Right,
            down: true,
        },
        PointerInput::Moved { x: 10.0, y: 20.0 },
    ];
    assert_eq!(inputs.len(), 4);
}

#[test]
fn every_intent_the_model_can_emit_exists() {
    let intents = vec![
        PlacementIntent::Batch(PlacementBatch::new(
            1,
            [BatchEntry {
                id: WindowId(1),
                target: Target::MoveAndSize(R),
            }],
        )),
        PlacementIntent::PlacementRestore {
            id: WindowId(1),
            rect: R,
        },
        PlacementIntent::RaiseCurtain {
            monitor: MON,
            participants: vec![Participant {
                id: WindowId(1),
                from: R,
                to: R.translate(640.0, 0.0),
                floating: false,
                sticky: false,
                opening: false,
                tucking: false,
                opacity: 100,
            }],
            focused: Some(WindowId(1)),
            // The movement's kind, per episode (ticket 36): which pair of knobs the
            // shell springs the stand-ins on, and the whole of what re-means the
            // participant's destination to "where the picture travels".
            motion: Motion::Workspace { dy: -1160.0 },
        },
        PlacementIntent::LowerCurtain { monitor: MON },
        PlacementIntent::Overlay {
            monitor: MON,
            hints: vec![
                OverlayHint::InsertionSeam { rect: Rect::new(640.0, 0.0, 400.0, 900.0) },
                // The overlay family's second tenant (ticket 25): one hint list per
                // monitor carries every surface drawn on it.
                // Whose ring it is travels with it: at rest the shell slots the ring
                // directly above that window in the z-order, so a float standing over
                // the focused column covers the ring instead of being covered by it.
                OverlayHint::FocusRing {
                    id: WindowId(1),
                    rect: R,
                    thickness: 4.0,
                    floating: false,
                    sticky: false,
                    corners: niriwin::model::config::CornerShape::Round,
                },
                // Its third, and the first that catches the mouse (ticket 26). The tabs
                // travel with it: an icon is read off a window, and the shell is not
                // allowed to ask the model which windows a column holds.
                OverlayHint::TabStrip {
                    rect: R,
                    tabs: vec![WindowId(1), WindowId(2)],
                    active: 1,
                    focused: true,
                    column: WindowId(1),
                    minimized: vec![false, false],
                },
            ],
        },
        PlacementIntent::Overview {
            monitor: MON,
            up: true,
        },
        // **The bar snapshot** (ticket 29): outbound by the same one-way channel as the
        // overlay hints, and deliberately not a getter on the layer state - a getter
        // would be a pull across a seam that only pushes. It is not an `OverlayHint`
        // either: the hint list is put out while overview is up, and the bar survives it.
        PlacementIntent::Bar(BarSnapshot {
            monitor: MON,
            pills: vec![Pill {
                label: "web".to_string(),
                active: true,
                // The two forms a column can take, and the whole of them: one program's
                // windows are one icon with dots, several programs are a framed group.
                // Both carry the column's focused window, because a click on the bar is
                // a landing addressed by name (ticket 30) and never by pixels.
                columns: vec![
                    Pip::Same {
                        exe: Some(r"C:\Windows\System32\notepad.exe".to_string()),
                        dots: 3,
                        window: WindowId(1),
                    },
                    Pip::Mixed {
                        exes: vec![Some("a.exe".to_string()), Some("b.exe".to_string())],
                        more: 0,
                        window: WindowId(2),
                    },
                ],
                faded: false,
            }],
            // The floating layer of the workspace on screen, and how it is standing.
            // The flag travels as a **value** in the picture: there is no getter on the
            // layer state, so the seam still only pushes.
            floats: vec![(WindowId(3), Some("c.exe".to_string()))],
            sunken: true,
            tasks: Default::default(),
            zones: Vec::new(),
            shelf: None,
            // The one addition to the seam's vocabulary (ticket `look/20`): the bar's
            // kind of motion, carried the same way the curtain's own `motion` field is.
            motion: Motion::Workspace { dy: 0.0 },
        }),
        PlacementIntent::Focus { id: WindowId(1) },
        PlacementIntent::Adopt { id: WindowId(1) },
        PlacementIntent::Release { id: WindowId(1) },
        PlacementIntent::Diagnostic(Diagnostic::Refused {
            id: WindowId(2),
            // Elevation stays a distinct reason from resistance, all the way out.
            reason: RefusalReason::Elevated,
            identity: "0x1234 Notepad".to_string(),
        }),
        PlacementIntent::Diagnostic(Diagnostic::StruckOut {
            id: WindowId(3),
            rect: R,
        }),
        PlacementIntent::Diagnostic(Diagnostic::BatchFailed {
            generation: 1,
            id: Some(WindowId(4)),
        }),
        PlacementIntent::Diagnostic(Diagnostic::Dormant { ours: false }),
        PlacementIntent::Diagnostic(Diagnostic::NoHardwareDevice),
        PlacementIntent::Diagnostic(Diagnostic::ConfigIgnored {
            key: "borders".to_string(),
        }),
        PlacementIntent::Diagnostic(Diagnostic::FloatingLayerSunken { monitor: MON }),
        PlacementIntent::Diagnostic(Diagnostic::ConfigRetired {
            key: "border-width".to_string(),
            replacement: "focus-ring.width".to_string(),
        }),
        PlacementIntent::Diagnostic(Diagnostic::RuleDropped {
            key: "app-id".to_string(),
        }),
        PlacementIntent::Diagnostic(Diagnostic::RuleTargetMissing {
            target: "open-on-output \"DP-9\"".to_string(),
        }),
        PlacementIntent::Diagnostic(Diagnostic::RuleApplied {
            id: WindowId(5),
            matched: "class=Notepad".to_string(),
            applied: "floating".to_string(),
        }),
        PlacementIntent::FloatingLayer {
            monitor: MON,
            floats: vec![WindowId(1)],
            sunken: true,
        },
        // **The one intent that changes the model by not one bit** (ticket 34) - the
        // pin is reality's state, and it comes back as the ordinary observation of a
        // style bit. The two requests to reality are not here at all: closing and
        // minimizing address the live foreground, which is the shell's to read.
        PlacementIntent::PinWindow {
            id: WindowId(1),
            pinned: true,
        },
        PlacementIntent::Exit,
    ];
    assert_eq!(intents.len(), 24);
}

#[test]
fn a_batch_moves_the_departing_windows_out_before_the_arriving_ones_in() {
    // Assembled in the wrong order on purpose: three arriving, two parking, mixed.
    let entries = [
        BatchEntry {
            id: WindowId(1),
            target: Target::MoveAndSize(R),
        },
        BatchEntry {
            id: WindowId(2),
            target: Target::MoveOnly { x: 4000.0, y: 0.0 },
        },
        BatchEntry {
            id: WindowId(3),
            target: Target::MoveAndSize(R),
        },
        BatchEntry {
            id: WindowId(4),
            target: Target::MoveOnly { x: 4000.0, y: 100.0 },
        },
        BatchEntry {
            id: WindowId(5),
            target: Target::MoveAndSize(R),
        },
    ];

    let batch = PlacementBatch::new(7, entries);
    let ids: Vec<u64> = batch.entries().iter().map(|e| e.id.0).collect();
    assert_eq!(
        ids,
        vec![2, 4, 1, 3, 5],
        "parking first, entering second, and stable within each half"
    );
    assert_eq!(batch.generation, 7);

    // The order is the whole constraint: after the split, no sized entry precedes an
    // unsized one.
    let mut seen_sized = false;
    for e in batch.entries() {
        if e.target.carries_size() {
            seen_sized = true;
        } else {
            assert!(!seen_sized, "a parking entry came after an entering one");
        }
    }
}

#[test]
fn an_empty_batch_is_a_legal_batch() {
    let batch = PlacementBatch::new(0, []);
    assert!(batch.is_empty());
    assert!(batch.entries().is_empty());
}
