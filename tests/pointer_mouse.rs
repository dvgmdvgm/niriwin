//! The mouse, at the seam: **pointer events in, placement intents out**, plus the two
//! pure rules the hook and the drop depend on.
//!
//! Three things are table-tested here because they are the three things that cannot be
//! observed from outside once the program is running:
//!
//! * **the swallow rule**, row by row, in both directions. Mod held means ours, Mod
//!   released means the application's - including the horizontal wheel, which is
//!   deliberately not taken.
//! * **the wheel arithmetic**: 120 versus 1, discrete step versus continuous scroll.
//! * **the drop rule**: drop point to nearest column seam.
//!
//! No Win32, no sleeping, no private field.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::events::{DomainEvent, DragEndCause, MonitorDesc, MouseButton, PointerInput};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::pointer::{
    self, is_discrete, monitor_at, seam_index, steps, strip_x, Act, Pointer, Verdict, DEFAULT_MOD,
    NOTCH,
};

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 940.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
const THIRD: f64 = 400.0;

// --------------------------------------------------------------------------------
// The swallow rule
// --------------------------------------------------------------------------------

fn wheel(horizontal: bool, delta: i32) -> PointerInput {
    PointerInput::Wheel { shift: false, horizontal, delta }
}

fn button(button: MouseButton, down: bool) -> PointerInput {
    PointerInput::Button { button, down }
}

const MOVE: PointerInput = PointerInput::Moved { x: 1.0, y: 2.0 };

#[test]
fn mod_held_means_every_bound_event_is_ours_and_swallowed() {
    let bound = [
        wheel(false, 120),
        wheel(false, 1),
        wheel(true, 120),
        wheel(true, 1),
        button(MouseButton::Right, true),
    ];
    for input in bound {
        let v = pointer::verdict(true, false, input);
        assert!(v.swallow, "{input:?} must not reach the application");
    }
}

#[test]
fn mod_released_means_the_application_sees_everything_untouched() {
    let every = [
        wheel(false, 120),
        wheel(false, 1),
        // The row that matters most: niri's own strip gesture, deliberately not taken,
        // because it would rob the browser, Excel and every code editor of two-finger
        // horizontal scrolling - silently and forever.
        wheel(true, 120),
        wheel(true, 1),
        button(MouseButton::Left, true),
        button(MouseButton::Left, false),
        button(MouseButton::Right, true),
        button(MouseButton::Right, false),
        button(MouseButton::Middle, true),
        button(MouseButton::Middle, false),
        MOVE,
    ];
    for input in every {
        let v = pointer::verdict(false, false, input);
        assert!(!v.swallow, "{input:?} was taken from the application");
        assert!(!v.caption_drag, "{input:?} started a drag without Mod");
    }
}

#[test]
fn ctrl_wheel_stays_the_application_s_zoom_unless_mod_is_held_beside_it() {
    let zoom = PointerInput::Zoom { delta: -120 };
    assert_eq!(pointer::verdict(false, false, zoom), pointer::Verdict::default());
    let v = pointer::verdict(true, false, zoom);
    assert!(v.swallow && v.report, "with Mod it is overview's canvas: {v:?}");
}

#[test]
fn the_middle_button_is_not_taken_even_under_mod() {
    // v0 does not take it: niri spells the strip on it, and a third way to do what the
    // wheel already does is not worth the row.
    for down in [true, false] {
        let v = pointer::verdict(true, false, button(MouseButton::Middle, down));
        assert_eq!(v, Verdict::default());
    }
}

#[test]
fn the_cursor_is_always_the_users() {
    // A swallowed move would freeze the pointer on screen.
    for mod_held in [true, false] {
        for taken in [true, false] {
            assert!(!pointer::verdict(mod_held, taken, MOVE).swallow);
        }
    }
}

/// **The one exception to the swallow rule**, and Windows' own price for the native
/// move loop: that loop follows a physically held button, and a press this hook
/// swallows never reaches the button state it reads - the move would open and close on
/// the same instant. The application sees one click; the alternative is a second move
/// path, which issue 12 forbade.
#[test]
fn mod_and_left_button_pass_the_down_through_and_synthesize_the_native_drag() {
    let v = pointer::verdict(true, false, button(MouseButton::Left, true));
    assert!(!v.swallow, "the move loop reads a button the hook did not eat");
    assert!(v.caption_drag, "one move path, not two");
    // The model hears nothing: MOVESIZESTART is about to arrive through the ordinary
    // door, and the drag frame opens there.
    assert!(!v.report);
}

/// Edge-dwell's guess starts at an unmodified press, and the hook is the only one who
/// sees it.
#[test]
fn an_unmodified_left_press_is_passed_through_and_reported() {
    let v = pointer::verdict(false, false, button(MouseButton::Left, true));
    assert!(!v.swallow);
    assert!(v.report);
}

#[test]
fn the_left_button_coming_up_is_passed_through_and_reported_both() {
    for mod_held in [true, false] {
        let v = pointer::verdict(mod_held, false, button(MouseButton::Left, false));
        // Passed: the OS move loop we synthesized ends on this very event.
        assert!(!v.swallow);
        // Reported: it is the drag latch's fourth closing condition, and a plain
        // native title-bar drag holds no Mod at all.
        assert!(v.report);
    }
}

#[test]
fn a_right_button_we_swallowed_has_its_release_swallowed_too() {
    // Down under Mod: ours, and the latch is set.
    let down = pointer::verdict(true, false, button(MouseButton::Right, true));
    assert!(down.swallow && down.report && down.rmb_taken);

    // The user let Mod go mid-gesture. The up is still ours - an application that
    // never saw the press must not see the release, and this is also what keeps the
    // context menu from appearing.
    let up = pointer::verdict(false, down.rmb_taken, button(MouseButton::Right, false));
    assert!(up.swallow && up.report);
    assert!(!up.rmb_taken, "the latch closes on the release");

    // A release whose press was never ours passes through untouched.
    let stray = pointer::verdict(false, false, button(MouseButton::Right, false));
    assert!(!stray.swallow && !stray.report);
}

#[test]
fn the_mouse_mod_role_defaults_to_win() {
    assert_eq!(DEFAULT_MOD, niriwin::model::input::WIN);
}

// --------------------------------------------------------------------------------
// Notched wheel versus precision touchpad
// --------------------------------------------------------------------------------

#[test]
fn a_notched_wheel_and_a_precision_touchpad_are_told_apart_by_magnitude() {
    // Issue 03: a mouse sends 120 per notch, a precision touchpad sends 1 per frame,
    // and the magnitude is the only signal there is.
    let table = [
        (120, true, 1),
        (-120, true, -1),
        (240, true, 2),
        (-360, true, -3),
        (1, false, 0),
        (-1, false, 0),
        (7, false, 0),
        (-59, false, 0),
        // Half a notch is the threshold, and it counts as one whole step.
        (60, true, 1),
    ];
    for (delta, discrete, n) in table {
        assert_eq!(is_discrete(delta), discrete, "delta {delta}");
        if discrete {
            assert_eq!(steps(delta), n, "delta {delta}");
        }
    }
    assert_eq!(NOTCH, 120);
}

#[test]
fn a_discrete_horizontal_wheel_steps_the_focus_and_a_continuous_one_scrolls() {
    let mut p = Pointer::new();
    assert_eq!(
        p.feed(wheel(true, 120)),
        vec![Act::Verb(Action::FocusColumnRight)]
    );
    assert_eq!(
        p.feed(wheel(true, -120)),
        vec![Act::Verb(Action::FocusColumnLeft)]
    );
    // A fast wheel sends whole multiples in one event and must not lose the extra ones.
    assert_eq!(
        p.feed(wheel(true, 240)),
        vec![
            Act::Verb(Action::FocusColumnRight),
            Act::Verb(Action::FocusColumnRight)
        ]
    );
    // Continuous: the strip is a surface, not a pager.
    assert_eq!(
        p.feed(wheel(true, 3)),
        vec![Act::Scroll {
            at: (0.0, 0.0),
            by: 3.0 * pointer::PX_PER_UNIT,
        }]
    );
}

#[test]
fn the_vertical_wheel_axis_is_reserved_for_workspaces() {
    // Wheel axes map as in niri: vertical means workspaces. Ticket 32 gives this its
    // meaning; reserving it here is what stops the axis being quietly repurposed.
    let mut p = Pointer::new();
    assert_eq!(
        p.feed(wheel(false, 120)),
        vec![Act::Workspace { up: true, steps: 1 }]
    );
    assert_eq!(
        p.feed(wheel(false, -240)),
        vec![Act::Workspace {
            up: false,
            steps: 2
        }]
    );
    assert_eq!(
        p.feed(wheel(false, 1)),
        vec![Act::Workspace { up: true, steps: 0 }]
    );
}

#[test]
fn the_right_button_gesture_turns_moves_into_width_and_height_and_nothing_else_does() {
    let mut p = Pointer::new();
    p.feed(PointerInput::Moved { x: 100.0, y: 100.0 });
    // Before the gesture a move means nothing at all.
    assert!(p.feed(PointerInput::Moved { x: 130.0, y: 90.0 }).is_empty());

    p.feed(button(MouseButton::Right, true));
    // Both axes at once: an interactive resize has no axis lock to choose. Both carry
    // the press point, which is where the cursor was when the button went down.
    let at = (130.0, 90.0);
    assert_eq!(
        p.feed(PointerInput::Moved { x: 150.0, y: 60.0 }),
        vec![
            Act::Width { at, by: 20.0 },
            Act::Height { at, by: -30.0 }
        ]
    );
    // And it stays the press point for the whole drag, however far the hand travels.
    assert_eq!(
        p.feed(PointerInput::Moved { x: 900.0, y: 60.0 }),
        vec![Act::Width { at, by: 750.0 }]
    );
    p.feed(button(MouseButton::Right, false));
    assert!(p.feed(PointerInput::Moved { x: 200.0, y: 200.0 }).is_empty());
}

#[test]
fn the_cursor_picks_the_monitor() {
    let monitors = [
        MonitorDesc {
            id: MonitorId(1),
            bounds: Rect::new(0.0, 0.0, 1200.0, 940.0),
            work_area: WORK,
            scale: 1.0,
            primary: true,
            key: None,
        },
        MonitorDesc {
            id: MonitorId(2),
            bounds: Rect::new(1200.0, 0.0, 800.0, 600.0),
            work_area: Rect::new(1200.0, 0.0, 800.0, 560.0),
            scale: 1.0,
            primary: false,
            key: None,
        },
    ];
    assert_eq!(monitor_at(&monitors, (10.0, 10.0)), Some(MonitorId(1)));
    assert_eq!(monitor_at(&monitors, (1500.0, 10.0)), Some(MonitorId(2)));
    // A position matching nothing still has to answer something.
    assert_eq!(monitor_at(&monitors, (9000.0, 9000.0)), Some(MonitorId(1)));
    assert_eq!(monitor_at(&[], (0.0, 0.0)), None);
}

// --------------------------------------------------------------------------------
// The drop rule
// --------------------------------------------------------------------------------

#[test]
fn a_drop_lands_in_the_nearest_column_seam() {
    // Three columns of 400 on a strip: [0,400) [400,800) [800,1200).
    let widths = [400.0, 400.0, 400.0];
    let xs = [0.0, 400.0, 800.0];
    let table = [
        // Before the first midpoint: in front of everything.
        (0.0, 0),
        (199.0, 0),
        // Exactly on a midpoint belongs to the column it is the middle of.
        (200.0, 0),
        (201.0, 1),
        (599.0, 1),
        (601.0, 2),
        (999.0, 2),
        // Past the last midpoint: the far end of the strip.
        (1001.0, 3),
        (99_999.0, 3),
        // A drop left of the strip's origin is still the front.
        (-500.0, 0),
    ];
    for (x, at) in table {
        assert_eq!(seam_index(&widths, &xs, x), at, "drop at {x}");
    }
    // A strip with no columns is a strip, not a null.
    assert_eq!(seam_index(&[], &[], 500.0), 0);
}

#[test]
fn ragged_column_widths_do_not_confuse_the_seam() {
    // Actual widths, never assigned ones: where the next column starts is decided by
    // what its windows landed at (issue 17).
    let widths = [200.0, 800.0, 100.0];
    let xs = [0.0, 200.0, 1000.0];
    assert_eq!(seam_index(&widths, &xs, 99.0), 0);
    assert_eq!(seam_index(&widths, &xs, 101.0), 1);
    assert_eq!(seam_index(&widths, &xs, 599.0), 1);
    assert_eq!(seam_index(&widths, &xs, 601.0), 2);
    assert_eq!(seam_index(&widths, &xs, 1051.0), 3);
}

#[test]
fn a_drop_point_is_a_screen_coordinate_and_the_strip_is_scrolled() {
    // The strip position of a drop: a screen coordinate plus wherever the viewport
    // currently sits on the strip, minus the monitor's own origin.
    assert_eq!(strip_x(500.0, 0.0, 0.0), 500.0);
    assert_eq!(strip_x(500.0, 0.0, 800.0), 1300.0);
    assert_eq!(strip_x(1700.0, 1200.0, 800.0), 1300.0);
}

// --------------------------------------------------------------------------------
// The seam: the whole model, driven by the mouse
// --------------------------------------------------------------------------------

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
    clock: u64,
}

impl Bench {
    fn with(n: u64) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            clock: 1_000,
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
        for i in 1..=n {
            b.feed(DomainEvent::WindowObserved {
                attrs: attrs(i),
                frame: Rect::new(i as f64 * 10.0, 100.0, 300.0, 300.0),
                minimized: false,
                monitor: MON,
                at_ms: i,
            });
        }
        b.feed(DomainEvent::FocusObserved {
            id: WindowId(1),
            monitor: MON,
            has_owner: false,
            at_ms: 100,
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

    fn point(&mut self, input: PointerInput) -> Vec<PlacementIntent> {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Pointer { input, at_ms })
    }

    /// The cursor, exactly as the hook reports it: the position ahead of every event
    /// it reports.
    fn at(&mut self, x: f64, y: f64) {
        self.point(PointerInput::Moved { x, y });
    }

    fn rect(&self, id: u64) -> Option<Rect> {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => Some(*r),
            _ => None,
        }
    }

    /// The strip as the user sees it, left to right.
    fn on_screen(&self) -> Vec<(u64, f64)> {
        let mut v: Vec<(u64, f64)> = self
            .placed
            .iter()
            .filter_map(|(id, t)| match t {
                Target::MoveAndSize(r) => Some((id.0, r.x)),
                Target::MoveOnly { .. } => None,
            })
            .collect();
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        v
    }

    /// A window with no thick frame: the floating layer by the predicate, born at the
    /// rectangle the gesture is to grab it by.
    fn float(&mut self, id: u64, r: Rect, monitor: MonitorId) {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::WindowObserved {
            attrs: WindowAttrs {
                style: WS_CAPTION,
                ..attrs(id)
            },
            frame: r,
            minimized: false,
            monitor,
            at_ms,
        });
    }

    /// A second monitor to the right of the first, for the floats a hand carries there.
    fn two_monitors(&mut self) {
        self.feed(DomainEvent::Topology {
            monitors: vec![
                MonitorDesc {
                    id: MON,
                    bounds: DESKTOP,
                    work_area: WORK,
                    scale: 1.0,
                    primary: true,
                    key: None,
                },
                MonitorDesc {
                    id: MON2,
                    bounds: Rect::new(1200.0, 0.0, 800.0, 940.0),
                    work_area: Rect::new(1200.0, 0.0, 800.0, 900.0),
                    scale: 1.0,
                    primary: false,
                    key: None,
                },
            ],
            desktop: Rect::new(0.0, 0.0, 2000.0, 940.0),
            at_ms: 0,
        });
    }

    /// Reality's report that a window landed somewhere - the door a float's own geometry
    /// comes back through, and the door an application's refusal comes back through too.
    fn moved(&mut self, id: u64, frame: Rect) {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::WindowMoved {
            id: WindowId(id),
            frame,
            at_ms,
        });
    }
}

#[test]
fn mod_and_wheel_scroll_the_strip_continuously_on_the_monitor_under_the_cursor() {
    let mut b = Bench::with(4);
    assert_eq!(b.rect(1).unwrap().x, 0.0);
    assert_eq!(b.rect(2).unwrap().x, THIRD);

    b.at(600.0, 400.0);
    b.point(wheel(true, 40));
    // A precision touchpad's continuous scroll: the viewport moved by exactly what the
    // finger asked for, and the strip did not.
    assert_eq!(b.rect(1).unwrap().x, -40.0 * pointer::PX_PER_UNIT);
    assert_eq!(b.rect(2).unwrap().x, THIRD - 40.0 * pointer::PX_PER_UNIT);

    // And back. Continuous means continuous - no snapping to a column.
    b.point(wheel(true, -40));
    assert_eq!(b.rect(1).unwrap().x, 0.0);
}

#[test]
fn a_discrete_wheel_notch_steps_the_focus_along_the_strip() {
    let mut b = Bench::with(4);
    b.at(600.0, 400.0);
    // Three columns fit in 1200; the fourth is parked.
    assert!(b.rect(4).is_none());

    // Three notches in one event - a fast wheel must not lose the extra ones.
    b.point(wheel(true, 3 * NOTCH));
    // Focus walked to the fourth column, the viewport followed by the minimum, and the
    // fourth column unparked in the same placement episode. Scrolling is therefore not
    // a separate mechanism.
    assert_eq!(b.rect(4).unwrap().x, 1200.0 - THIRD);
    assert!(b.rect(1).is_none(), "the first column scrolled off and parked");
}

#[test]
fn a_wheel_without_mod_never_reaches_the_model_at_all() {
    // Belt and braces for the rule the hook enforces: nothing in the model can be
    // reached by an event the table refuses to swallow.
    let mut b = Bench::with(3);
    b.at(600.0, 400.0);
    let before = b.on_screen();
    for input in [wheel(true, 120), wheel(false, 120)] {
        assert!(!pointer::verdict(false, false, input).report);
    }
    assert_eq!(b.on_screen(), before);
}

#[test]
fn mod_and_right_drag_set_a_custom_column_width_horizontally() {
    let mut b = Bench::with(3);
    // The right half of the first column: its right edge is the one in hand.
    b.at(300.0, 400.0);
    b.point(button(MouseButton::Right, true));

    // Focus picks the column: window 1 is focused, so column 0 is the one that grows.
    b.at(380.0, 400.0);
    assert_eq!(b.rect(1).unwrap().w, THIRD + 80.0);
    // The neighbours moved by the **actual** width, which is the only width the strip
    // is ever laid out with.
    assert_eq!(b.rect(2).unwrap().x, THIRD + 80.0);

    // Continuing the same gesture keeps moving it, and shrinking works the same way.
    b.at(320.0, 400.0);
    assert_eq!(b.rect(1).unwrap().w, THIRD + 20.0);

    b.point(button(MouseButton::Right, false));
    b.at(900.0, 400.0);
    assert_eq!(b.rect(1).unwrap().w, THIRD + 20.0, "the gesture is over");
}

#[test]
fn a_custom_width_resumes_the_preset_cycle_by_the_ladder() {
    use niriwin::model::events::Chord;
    use niriwin::model::input::{WIN, VK_T};

    let mut b = Bench::with(3);
    b.at(300.0, 400.0);
    b.point(button(MouseButton::Right, true));
    // 400 -> 470, which is between the 1/3 and the 1/2 preset.
    b.at(370.0, 400.0);
    b.point(button(MouseButton::Right, false));
    assert_eq!(b.rect(1).unwrap().w, 470.0);

    // The ladder: the nearest preset strictly wider than the actual width, never a
    // remembered index (issue 17).
    b.clock += 1;
    let at_ms = b.clock;
    b.feed(DomainEvent::Key {
        chord: Chord {
            vk: VK_T,
            modifiers: WIN,
        },
        at_ms,
    });
    assert_eq!(b.rect(1).unwrap().w, 600.0);
}

#[test]
fn mod_and_right_drag_set_a_fixed_height_share_vertically() {
    use niriwin::model::events::Chord;
    use niriwin::model::input::{WIN, VK_OEM_COMMA, VK_RIGHT};

    // Two windows in one column, so a height share has something to divide.
    let mut b = Bench::with(2);
    b.clock += 1;
    let at_ms = b.clock;
    // Window 2 steps in under window 1: `Win+Right`, then `Win+,`.
    for vk in [VK_RIGHT, VK_OEM_COMMA] {
        b.feed(DomainEvent::Key { chord: Chord { vk, modifiers: WIN }, at_ms });
    }
    // Consume focuses the pulled-in window, and two autos split the viewport.
    assert_eq!(b.rect(1).unwrap().h, 450.0);
    assert_eq!(b.rect(2).unwrap().h, 450.0);

    // The bottom half of the *bottom* window: the seam in hand is the one under it.
    b.at(100.0, 800.0);
    b.point(button(MouseButton::Right, true));
    b.at(100.0, 890.0);
    // The window the hand is on took a fixed share; the auto one splits what is left.
    let tall = b.rect(2).unwrap().h;
    assert_eq!(tall, 540.0);
    assert_eq!(b.rect(1).unwrap().h, 900.0 - 540.0);
}

/// A float born over the middle of the strip: inside the second column, and straddling
/// the seam between the first and the second.
const FLOAT: Rect = Rect::new(200.0, 200.0, 400.0, 300.0);

/// **The floating layer answers the same gesture the strip does**, and the press reaches
/// it first because it is above the strip. A float's whole handle on screen is its own
/// body - there is nothing else of it to grab - so the quadrant the press landed on
/// names the two edges in hand, exactly as the half of a column names the one.
#[test]
fn mod_and_right_drag_resize_the_float_under_the_press() {
    let mut b = Bench::with(3);
    b.float(9, FLOAT, MON);
    // The courier never authored its geometry: the window is already where it is.
    assert!(b.rect(9).is_none());

    // The bottom-right quadrant of the float - and squarely inside the second column,
    // which is what the press would have grabbed had the layer not been above it.
    b.at(500.0, 400.0);
    b.point(button(MouseButton::Right, true));
    b.at(560.0, 440.0);
    assert_eq!(b.rect(9).unwrap(), Rect::new(200.0, 200.0, 460.0, 340.0));
    assert_eq!(b.rect(2).unwrap().w, THIRD, "the column under it was not touched");

    // The float is read **once, at the press**: the drag keeps resizing it after the
    // cursor has left the rectangle it grabbed.
    b.at(900.0, 440.0);
    assert_eq!(b.rect(9).unwrap().w, 800.0);

    b.point(button(MouseButton::Right, false));
    b.at(1000.0, 440.0);
    assert_eq!(b.rect(9).unwrap().w, 800.0, "the gesture is over");
}

/// The other two edges, by the other quadrant: the corner in hand follows the cursor and
/// the one across from it stands still - which is the whole of what an edge being in
/// hand means.
#[test]
fn the_quadrant_of_the_press_names_which_corner_of_a_float_is_in_hand() {
    let mut b = Bench::with(3);
    b.float(9, FLOAT, MON);

    b.at(250.0, 250.0);
    b.point(button(MouseButton::Right, true));
    b.at(210.0, 230.0);
    // 600 and 500 - the far corner - are still where they were.
    assert_eq!(b.rect(9).unwrap(), Rect::new(160.0, 180.0, 440.0, 320.0));

    // Pulled the left edge clean past the right one: the float stops at its floor and
    // the edge that is not in hand still has not moved.
    b.at(1000.0, 230.0);
    let r = b.rect(9).unwrap();
    assert_eq!(r.w, 1.0);
    assert_eq!(r.right(), 600.0);
}

/// **A sunken layer has nothing on screen to point at.** Its floats sit under the strip's
/// windows, so the press goes through to the column - the same rule that keeps the focus
/// ring off a sunken float.
#[test]
fn a_float_of_a_sunken_layer_is_not_what_the_press_grabbed() {
    use niriwin::model::events::Chord;
    use niriwin::model::input::{WIN, SHIFT, VK_F};

    let mut b = Bench::with(3);
    b.float(9, FLOAT, MON);
    b.clock += 1;
    let at_ms = b.clock;
    b.feed(DomainEvent::Key {
        chord: Chord {
            vk: VK_F,
            modifiers: WIN | SHIFT,
        },
        at_ms,
    });
    let before = b.rect(9);

    // Inside the float, and on the right half of the first column.
    b.at(300.0, 400.0);
    b.point(button(MouseButton::Right, true));
    b.at(360.0, 400.0);
    assert_eq!(b.rect(1).unwrap().w, THIRD + 60.0);
    assert_eq!(b.rect(9), before, "a float under the strip is not grabbable");
}

/// **A pinned float was never sunk, so it is never out of reach either.** Sinking it
/// would strip the very bit the user set, so such a window is in no stacking list at all:
/// it stays on top of the columns and stays pointable. The sunken test is therefore asked
/// of the float, not of the layer.
#[test]
fn sinking_the_layer_leaves_a_pinned_float_grabbable() {
    use niriwin::model::attrs::WS_EX_TOPMOST;
    use niriwin::model::events::Chord;
    use niriwin::model::input::{WIN, SHIFT, VK_F};

    let mut b = Bench::with(3);
    b.clock += 1;
    let at_ms = b.clock;
    // Pinned by reality, which is the only place a pin lives. The same style tier that
    // catches a missing thick frame catches this one, so it is a float.
    b.feed(DomainEvent::WindowObserved {
        attrs: WindowAttrs {
            ex_style: WS_EX_TOPMOST,
            ..attrs(9)
        },
        frame: FLOAT,
        minimized: false,
        monitor: MON,
        at_ms,
    });
    b.clock += 1;
    let at_ms = b.clock;
    b.feed(DomainEvent::Key {
        chord: Chord {
            vk: VK_F,
            modifiers: WIN | SHIFT,
        },
        at_ms,
    });

    b.at(500.0, 400.0);
    b.point(button(MouseButton::Right, true));
    b.at(560.0, 400.0);
    assert_eq!(b.rect(9).unwrap().w, 460.0);
    assert_eq!(b.rect(2).unwrap().w, THIRD, "the column under it was not touched");
}

/// Two floats over one another. The layer's own MRU is Windows' and no event reports it,
/// so the model answers with the one thing it can honestly see: the focused float is the
/// one in hand, and id order decides between two the focus is on neither of.
#[test]
fn the_focused_float_wins_an_overlap() {
    let mut b = Bench::with(3);
    b.float(8, FLOAT, MON);
    b.float(9, FLOAT.translate(40.0, 40.0), MON);
    b.clock += 1;
    let at_ms = b.clock;
    // Focus on 9; id order alone would have handed the press to 8.
    b.feed(DomainEvent::FocusObserved {
        id: WindowId(9),
        monitor: MON,
        has_owner: false,
        at_ms,
    });
    let eight = b.rect(8);

    // Inside both rectangles, and on the right half of 9.
    b.at(500.0, 400.0);
    b.point(button(MouseButton::Right, true));
    b.at(530.0, 400.0);
    assert_eq!(b.rect(9).unwrap().w, 430.0);
    assert_eq!(b.rect(8), eight, "the float the focus is not on stayed put");
}

/// **A float's rectangle is a virtual-desktop one, so the hit test is too.** A hand can
/// carry a float onto a monitor whose workspace it does not belong to - nothing in the
/// model reseats it, and nothing should: what the eye points at is the window, wherever it
/// has been put. Asking only the press monitor's own layer handed the gesture to a column
/// on the *other* monitor instead, by way of the focus fallback.
#[test]
fn a_float_carried_onto_another_monitor_is_still_the_thing_under_the_press() {
    let mut b = Bench::with(3);
    b.two_monitors();
    b.float(9, FLOAT, MON);
    // Dragged there by its title bar: reality reports the landing, the courier writes it
    // down, and the float's workspace is still the first monitor's.
    b.moved(9, Rect::new(1300.0, 200.0, 400.0, 300.0));
    let first = b.rect(1).unwrap().w;

    b.at(1600.0, 400.0);
    b.point(button(MouseButton::Right, true));
    b.at(1660.0, 400.0);
    assert_eq!(b.rect(9).unwrap().w, 460.0);
    assert_eq!(b.rect(1).unwrap().w, first, "no column on either monitor was touched");
}

/// The same rule at the seam, which is the common way to meet it: half of the float is
/// over one monitor and half over the next, and both halves are the same handle.
#[test]
fn a_float_across_the_monitor_seam_is_grabbable_on_the_far_side() {
    let mut b = Bench::with(3);
    b.two_monitors();
    b.float(9, FLOAT, MON);
    b.moved(9, Rect::new(1000.0, 200.0, 400.0, 300.0));
    let first = b.rect(1).unwrap().w;

    // x = 1300 is past the seam at 1200, and still inside the float.
    b.at(1300.0, 400.0);
    b.point(button(MouseButton::Right, true));
    b.at(1360.0, 400.0);
    assert_eq!(b.rect(9).unwrap().w, 460.0);
    assert_eq!(b.rect(1).unwrap().w, first, "no column on either monitor was touched");
}

/// **An application that will not be made that small is not allowed to walk the edge that
/// is standing still.** The courier writes every rectangle reality reports straight back
/// into the store the gesture reads from, so one refused frame used to become the next
/// frame's anchor - and the window crept sideways by the whole of the refusal, for good.
///
/// The floor is 1 px, so *every* drag of a left or top edge to its stop asks an
/// application for less than it will give. This is the common case, not the exotic one.
#[test]
fn an_application_that_refuses_the_size_does_not_walk_the_edge_that_stands_still() {
    let mut b = Bench::with(3);
    b.float(9, FLOAT, MON);
    let far = (FLOAT.right(), FLOAT.bottom());

    // The top-left quadrant: both far edges are the ones that must not move.
    b.at(250.0, 250.0);
    b.point(button(MouseButton::Right, true));
    for step in 1..=5 {
        b.at(250.0 - 40.0 * step as f64, 250.0);
        // The application honours the position and refuses to go under 500 wide, which is
        // what a real one does through `WM_GETMINMAXINFO`.
        let asked = b.rect(9).unwrap();
        b.moved(9, Rect::new(asked.x, asked.y, asked.w.max(500.0), asked.h));
    }
    let r = b.rect(9).unwrap();
    assert_eq!((r.right(), r.bottom()), far, "the far corner stood still");
    // The press sat 50 px inside the left edge, so with the cursor down at 50 the edge it
    // is carrying belongs at 0 - still exactly under the hand, five refusals later.
    assert_eq!(r.x, 0.0);

    // The gesture over, reality is believed again: the latch is what withholds the
    // landing, and between gestures the model is a courier and nothing else.
    b.point(button(MouseButton::Right, false));
    b.moved(9, Rect::new(0.0, 200.0, 500.0, 300.0));
    b.at(100.0, 250.0);
    b.point(button(MouseButton::Right, true));
    b.at(140.0, 250.0);
    // 460, not 560: the next gesture started from the application's own 500, which is the
    // number on screen.
    assert_eq!(b.rect(9).unwrap().w, 460.0);
}

#[test]
fn a_native_title_bar_drag_re_inserts_at_the_nearest_seam_on_the_drop() {
    let mut b = Bench::with(3);
    // The user takes the first window by its title bar. Inside the frame the model
    // forces no geometry at all.
    b.clock += 1;
    let at_ms = b.clock;
    b.feed(DomainEvent::DragStarted {
        id: WindowId(1),
        at_ms,
    });
    let during = b.on_screen();
    b.clock += 1;
    let at_ms = b.clock;
    b.feed(DomainEvent::WindowMoved {
        id: WindowId(1),
        frame: Rect::new(950.0, 30.0, 400.0, 900.0),
        at_ms,
    });
    assert_eq!(
        b.on_screen()
            .iter()
            .filter(|(id, _)| *id != 1)
            .collect::<Vec<_>>(),
        during.iter().filter(|(id, _)| *id != 1).collect::<Vec<_>>(),
        "neighbours do not re-flow while a window is in hand"
    );

    // Dropped past the midpoint of the third column: the window lands last.
    b.clock += 1;
    let at_ms = b.clock;
    b.feed(DomainEvent::DragEnded {
        id: WindowId(1),
        cause: DragEndCause::MoveSizeEnd,
        drop_point: (1150.0, 300.0),
        at_ms,
    });
    assert_eq!(
        b.on_screen().iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![2, 3, 1]
    );
}

#[test]
fn the_latch_closes_on_button_up_even_when_the_drag_end_never_arrives() {
    let mut b = Bench::with(3);
    b.clock += 1;
    let at_ms = b.clock;
    b.feed(DomainEvent::DragStarted {
        id: WindowId(1),
        at_ms,
    });

    // No MOVESIZEEND, ever - the case the fourth closing condition exists for. The
    // hook reports the cursor ahead of the button, exactly as it does live.
    b.at(1150.0, 300.0);
    b.point(button(MouseButton::Left, false));

    assert_eq!(
        b.on_screen().iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![2, 3, 1],
        "the drop point decided the new place"
    );
}

#[test]
fn a_button_up_with_nothing_in_hand_does_nothing_at_all() {
    // Every left-button release is reported, gesture or no gesture: an ordinary click
    // must cost the strip nothing.
    let mut b = Bench::with(3);
    let before = b.on_screen();
    b.at(600.0, 400.0);
    let out = b.point(button(MouseButton::Left, false));
    assert!(out.is_empty());
    assert_eq!(b.on_screen(), before);
}

/// **Dropping the moves in between is free** - which is what lets the hook's queue keep
/// only the latest cursor position under a fast drag instead of replaying the whole path
/// through a relayout each (the resize crawling seconds behind the hand).
#[test]
fn a_coalesced_drag_moves_the_width_exactly_as_far_as_every_step_would_have() {
    let mut every = Pointer::new();
    let mut latest = Pointer::new();
    for p in [&mut every, &mut latest] {
        p.feed(PointerInput::Moved { x: 100.0, y: 100.0 });
        p.feed(button(MouseButton::Right, true));
    }

    let mut sum = 0.0;
    for x in [110.0, 137.0, 190.0, 260.0] {
        for act in every.feed(PointerInput::Moved { x, y: 100.0 }) {
            match act {
                Act::Width { by, .. } => sum += by,
                other => panic!("a horizontal drag said {other:?}"),
            }
        }
    }
    assert_eq!(
        latest.feed(PointerInput::Moved { x: 260.0, y: 100.0 }),
        vec![Act::Width {
            at: (100.0, 100.0),
            by: sum
        }]
    );
}

/// **The cursor picks the column the gesture resizes**, not focus. Grabbing a column
/// is pointing at the body of its windows, which is the only handle it has on screen.
#[test]
fn the_resize_gesture_takes_the_column_under_the_press_and_not_the_focused_one() {
    let mut b = Bench::with(3);
    // Focus is on the first column; the press lands on the second one's body.
    assert_eq!(b.rect(1).unwrap().w, THIRD);
    // The right half of its body: the right edge is the one in hand.
    let on_2 = b.rect(2).unwrap().x + 300.0;

    b.at(on_2, 400.0);
    b.point(button(MouseButton::Right, true));
    b.point(PointerInput::Moved {
        x: on_2 + 150.0,
        y: 400.0,
    });
    b.point(button(MouseButton::Right, false));

    assert_eq!(b.rect(2).unwrap().w, THIRD + 150.0);
    assert_eq!(b.rect(1).unwrap().w, THIRD, "the focused column is untouched");
}

/// The anchor is the press, so a drag that runs off the column it started on keeps
/// pulling that column's edge - the edge itself runs away under the hand.
#[test]
fn the_column_is_read_at_the_press_and_the_drag_cannot_wander_onto_its_neighbour() {
    let mut b = Bench::with(2);
    let on_1 = b.rect(1).unwrap().x + 300.0;

    b.at(on_1, 400.0);
    b.point(button(MouseButton::Right, true));
    // Well past where the second column started out, which the first has swallowed by
    // the time the cursor gets there.
    b.point(PointerInput::Moved { x: 700.0, y: 400.0 });
    b.point(button(MouseButton::Right, false));

    assert_eq!(b.rect(1).unwrap().w, THIRD + (700.0 - on_1));
    assert_eq!(
        b.rect(2).unwrap().w,
        THIRD,
        "the column the drag ran over is not the column it is pulling"
    );
}

/// A press that hit no column at all still has to do something, and what it does is
/// what every other verb does: address focus.
#[test]
fn a_press_past_the_end_of_the_strip_falls_back_to_the_focused_column() {
    let mut b = Bench::with(2);
    let empty = 2.0 * THIRD + 50.0;
    assert!(empty < WORK.w, "the point really is on the monitor");

    b.at(empty, 400.0);
    b.point(button(MouseButton::Right, true));
    b.point(PointerInput::Moved {
        x: empty + 60.0,
        y: 400.0,
    });
    b.point(button(MouseButton::Right, false));

    assert_eq!(b.rect(1).unwrap().w, THIRD + 60.0);
    assert_eq!(b.rect(2).unwrap().w, THIRD);
}

/// **A grab is held until the button comes up.** The edge being pulled runs away under
/// the hand, and a shrinking column runs out from under the press point altogether -
/// a column read afresh from that point would hand the rest of the gesture to whoever
/// slid in underneath.
#[test]
fn a_shrinking_column_that_slides_out_from_under_the_press_is_still_the_one_being_pulled() {
    let mut b = Bench::with(3);
    let on_2 = b.rect(2).unwrap().x + 300.0;

    b.at(on_2, 400.0);
    b.point(button(MouseButton::Right, true));
    // Column 2 is now 100 wide, so the press point sits over column 3.
    b.point(PointerInput::Moved {
        x: on_2 - 300.0,
        y: 400.0,
    });
    b.point(PointerInput::Moved {
        x: on_2 - 350.0,
        y: 400.0,
    });
    b.point(button(MouseButton::Right, false));

    assert_eq!(b.rect(2).unwrap().w, THIRD - 350.0);
    assert_eq!(
        b.rect(3).unwrap().w,
        THIRD,
        "the column that slid under the cursor is not the column in hand"
    );
}

/// **The half of the column the press landed on is the edge the drag pulls**, as it is
/// on any window frame: a grab on the left half moves the left edge, so dragging left
/// widens the column and its right edge stays exactly where it was.
#[test]
fn a_grab_on_the_left_half_pulls_the_left_edge_and_leaves_the_right_one_standing() {
    let mut b = Bench::with(3);
    let right_edge = b.rect(2).unwrap().x + THIRD;
    let on_2 = b.rect(2).unwrap().x + 10.0;

    b.at(on_2, 400.0);
    b.point(button(MouseButton::Right, true));
    b.point(PointerInput::Moved {
        x: on_2 - 150.0,
        y: 400.0,
    });
    b.point(button(MouseButton::Right, false));

    let r = b.rect(2).unwrap();
    assert_eq!(r.w, THIRD + 150.0, "dragging left widened it");
    assert_eq!(r.x + r.w, right_edge, "the edge not in hand stood still");
}

/// **The seam in hand is the one the press named, and the window is the one the eye
/// says** - not the column's focused one. A press on a window's top half is a press on
/// the seam it shares with the window above, and dragging a seam down grows what is
/// above it.
#[test]
fn the_top_half_of_a_window_drags_the_seam_it_shares_with_the_one_above() {
    let mut b = two_in_one_column();
    // Window 2 is the lower of the two and the focused one; the press lands on its top
    // half, which is the seam between it and window 1.
    b.at(100.0, 500.0);
    b.point(button(MouseButton::Right, true));
    b.at(100.0, 590.0);
    b.point(button(MouseButton::Right, false));

    assert_eq!(b.rect(1).unwrap().h, 540.0, "the seam dragged down grew the one above");
    assert_eq!(b.rect(2).unwrap().h, 360.0);

    // The same seam from the other side of it: the bottom half of the window above.
    // The old rule aimed the gesture at the column's focused window instead, and this
    // is the press where the two part company.
    let mut c = two_in_one_column();
    c.at(100.0, 400.0);
    c.point(button(MouseButton::Right, true));
    c.at(100.0, 490.0);
    c.point(button(MouseButton::Right, false));

    assert_eq!(c.rect(1).unwrap().h, 540.0);
    assert_eq!(c.rect(2).unwrap().h, 360.0);
}

/// The topmost window has no seam above it: a column starts at the top of the
/// workspace, and there is nothing up there to take the room from.
#[test]
fn the_top_half_of_the_topmost_window_has_no_seam_to_drag() {
    let mut b = two_in_one_column();
    let before = (b.rect(1).unwrap().h, b.rect(2).unwrap().h);

    b.at(100.0, 100.0);
    b.point(button(MouseButton::Right, true));
    b.at(100.0, 300.0);
    b.point(button(MouseButton::Right, false));

    assert_eq!((b.rect(1).unwrap().h, b.rect(2).unwrap().h), before);
}

/// Two windows in one column, the second consumed into the first and focused there.
fn two_in_one_column() -> Bench {
    use niriwin::model::events::Chord;
    use niriwin::model::input::{WIN, VK_OEM_COMMA, VK_RIGHT};

    let mut b = Bench::with(2);
    b.clock += 1;
    let at_ms = b.clock;
    // Window 2 steps in under window 1: `Win+Right`, then `Win+,`.
    for vk in [VK_RIGHT, VK_OEM_COMMA] {
        b.feed(DomainEvent::Key { chord: Chord { vk, modifiers: WIN }, at_ms });
    }
    assert_eq!(b.rect(1).unwrap().h, 450.0);
    assert_eq!(b.rect(2).unwrap().h, 450.0);
    b
}

// --------------------------------------------------------------------------------
// The content drag's trail: moves are reported while the left button is held
// --------------------------------------------------------------------------------

#[test]
fn an_unmodified_move_is_reported_while_the_left_button_is_held_and_never_swallowed() {
    for mod_held in [true, false] {
        let v = pointer::verdict_held(mod_held, false, true, MOVE);
        assert!(v.report, "the model follows the load after it leaves the bar");
        assert!(!v.swallow, "the cursor is always the user's");
    }
    // Released, it is the old table: a move is reported only inside a resize.
    assert!(!pointer::verdict_held(false, false, false, MOVE).report);
    assert!(pointer::verdict_held(false, true, false, MOVE).report);
    // Only moves change; the held flag touches no other row.
    let wheel = wheel(true, 120);
    assert_eq!(pointer::verdict_held(false, false, true, wheel), pointer::verdict(false, false, wheel));
}

#[test]
fn shift_on_the_vertical_wheel_carries_the_column_to_the_next_workspace() {
    let mut p = Pointer::new();
    let shifted = |delta| PointerInput::Wheel { shift: true, horizontal: false, delta };
    assert_eq!(p.feed(shifted(120)), vec![Act::Verb(Action::MoveColumnToWorkspaceUp)]);
    assert_eq!(
        p.feed(shifted(-240)),
        vec![Act::Verb(Action::MoveColumnToWorkspaceDown); 2]
    );
    // A touchpad's many small events are one step each, as for the plain switch.
    assert_eq!(p.feed(shifted(-1)), vec![Act::Verb(Action::MoveColumnToWorkspaceDown)]);
}

// --------------------------------------------------------------------------------
// The wheel gesture holds its monitor until Mod comes up
// --------------------------------------------------------------------------------

#[test]
fn the_pointer_machine_aims_every_notch_of_a_hold_at_the_first_one() {
    let mut p = Pointer::new();
    p.feed(PointerInput::Moved { x: 600.0, y: 400.0 });
    let at_a = |acts: Vec<Act>| match acts[..] {
        [Act::Scroll { at, .. }] => at,
        ref other => panic!("{other:?}"),
    };
    assert_eq!(at_a(p.feed(wheel(true, 40))), (600.0, 400.0));
    // An application drags the cursor onto the other screen mid-gesture.
    p.feed(PointerInput::Moved { x: 1500.0, y: 400.0 });
    assert_eq!(at_a(p.feed(wheel(true, 40))), (600.0, 400.0));
    // Mod up closes the hold; the next gesture reads the cursor afresh.
    p.feed(PointerInput::ModUp);
    assert_eq!(at_a(p.feed(wheel(true, 40))), (1500.0, 400.0));
}

fn second_screen_bench() -> Bench {
    let mut b = Bench::with(3);
    b.two_monitors();
    for id in [4, 5] {
        b.clock += 1;
        let at_ms = b.clock;
        b.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(1300.0 + id as f64, 100.0, 300.0, 300.0),
            minimized: false,
            monitor: MON2,
            at_ms,
        });
    }
    b
}

#[test]
fn a_strip_scroll_stays_on_the_monitor_of_its_first_notch() {
    let mut b = second_screen_bench();
    b.at(600.0, 400.0);
    b.point(wheel(true, 40));
    b.at(1500.0, 400.0);
    let x5 = b.rect(5).unwrap().x;
    b.point(wheel(true, 40));
    assert_eq!(b.rect(1).unwrap().x, -80.0 * pointer::PX_PER_UNIT);
    assert_eq!(b.rect(5).unwrap().x, x5, "the other screen's strip did not move");
    // Mod up; the next gesture is about the screen the cursor is on.
    b.point(PointerInput::ModUp);
    b.point(wheel(true, 40));
    assert_eq!(b.rect(5).unwrap().x, x5 - 40.0 * pointer::PX_PER_UNIT);
}

#[test]
fn a_workspace_switch_stays_on_the_monitor_of_its_first_notch() {
    for notch in [-NOTCH, -1] {
        let mut b = second_screen_bench();
        b.at(600.0, 400.0);
        b.point(wheel(false, notch));
        assert!(b.rect(1).is_none(), "the first notch left the workspace of screen one");
        b.at(1500.0, 400.0);
        b.point(wheel(false, notch));
        assert!(b.rect(4).is_some(), "screen two was not touched by the held gesture");
        b.point(PointerInput::ModUp);
        b.point(wheel(false, notch));
        assert!(b.rect(4).is_none(), "after Mod up the cursor's screen switches");
    }
}

#[test]
fn a_carry_stays_on_the_monitor_of_its_first_notch() {
    let mut b = second_screen_bench();
    // Focus sits on the second screen, the cursor on the first: the gesture is about
    // the cursor's screen.
    b.feed(DomainEvent::FocusObserved { id: WindowId(4), monitor: MON2, has_owner: false, at_ms: 500 });
    b.at(600.0, 400.0);
    let shifted = PointerInput::Wheel { shift: true, horizontal: false, delta: -NOTCH };
    b.point(shifted);
    // Window 1 left its screen's first workspace and took the view with it.
    assert!(b.rect(2).is_none(), "the cursor's screen carried a column away");
    assert!(b.rect(4).is_some());
    b.at(1500.0, 400.0);
    b.point(shifted);
    assert!(b.rect(4).is_some(), "the held gesture never reaches the second screen");
}

// Ticket niri-drag/05: with a drag frame open the right button is ours, `Mod` or not.
#[test]
fn a_right_press_with_a_drag_frame_open_is_swallowed_and_reported_and_its_up_is_swallowed() {
    let down = PointerInput::Button { button: MouseButton::Right, down: true };
    let up = PointerInput::Button { button: MouseButton::Right, down: false };
    for mod_held in [true, false] {
        let v = pointer::verdict_buttons(mod_held, false, false, false, true, down);
        assert!(v.swallow && v.report && v.rmb_taken, "{mod_held}: {v:?}");
        let u = pointer::verdict_buttons(mod_held, v.rmb_taken, false, false, true, up);
        assert!(u.swallow && u.report && !u.rmb_taken, "{u:?}");
    }
    let v = pointer::verdict_buttons(false, false, false, false, false, down);
    assert_eq!(v, pointer::verdict(false, false, down), "no frame, no Mod: untouched");
    assert!(!v.swallow && !v.report);
}

// One-scene stage 2, ticket 08: with a drag frame open the middle button is ours too.
#[test]
fn a_middle_press_with_a_drag_frame_open_is_swallowed_and_reported_and_its_up_is_swallowed() {
    let down = PointerInput::Button { button: MouseButton::Middle, down: true };
    let up = PointerInput::Button { button: MouseButton::Middle, down: false };
    for mod_held in [true, false] {
        let v = pointer::verdict_buttons(mod_held, false, false, false, true, down);
        assert!(v.swallow && v.report && v.mmb_taken && !v.rmb_taken, "{mod_held}: {v:?}");
        let u = pointer::verdict_buttons(mod_held, false, v.mmb_taken, false, true, up);
        assert!(u.swallow && u.report && !u.mmb_taken, "{u:?}");
        // The frame closing between press and release does not unpair them.
        let late = pointer::verdict_buttons(mod_held, false, v.mmb_taken, false, false, up);
        assert!(late.swallow && late.report && !late.mmb_taken, "{late:?}");
    }
    // The bit rides through the right button's rows.
    let r = pointer::verdict_buttons(false, false, true, false, true, PointerInput::Button { button: MouseButton::Right, down: true });
    assert!(r.mmb_taken && r.rmb_taken, "{r:?}");
}

#[test]
fn with_no_frame_open_the_middle_button_passes_through_as_before() {
    for down in [true, false] {
        let input = PointerInput::Button { button: MouseButton::Middle, down };
        for mod_held in [true, false] {
            let v = pointer::verdict_buttons(mod_held, false, false, false, false, input);
            assert_eq!(v, pointer::verdict(mod_held, false, input));
            assert!(!v.swallow && !v.report && !v.mmb_taken, "{v:?}");
        }
    }
}
