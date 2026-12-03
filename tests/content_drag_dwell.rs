//! Edge scroll on the live strip: a known load pushed into the band at a monitor's edge carries
//! the strip along, and the drag's end settles it on a column. Only `DomainEvent`s in, only
//! intents out.

use niriwin::model::actions::Action;
use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{
    Chord, ContentDragEvent, DomainEvent, DragEndCause, MonitorDesc, MouseButton, PointerInput,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);

struct Bench {
    layout: Layout,
    rects: Vec<(WindowId, Rect)>,
    now: u64,
}

impl Bench {
    /// Five settled windows, scrolled so the fourth peeks in from the right.
    fn new(guess: bool) -> Bench {
        let mut b = Bench { layout: Layout::new(64), rects: Vec::new(), now: 100 };
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc {
                id: MON,
                bounds: DESKTOP,
                work_area: DESKTOP,
                scale: 1.0,
                primary: true,
                key: None,
            }],
            desktop: DESKTOP,
            at_ms: 0,
        });
        let mut c = Config::default();
        c.content_drag.guess = guess;
        b.feed(DomainEvent::Configured { config: Box::new(c), at_ms: 1 });
        for id in 1u64..=5 {
            b.feed(DomainEvent::WindowObserved {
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
                    identity: Identity {
                        class: Some("Window".to_string()),
                        exe: Some(r"C:\w.exe".to_string()),
                        title: Some(String::new()),
                    },
                },
                frame: Rect::new(0.0, 100.0, 400.0, 600.0),
                minimized: false,
                monitor: MON,
                at_ms: id,
            });
        }
        b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 5 });
        for (id, r) in b.rects.clone() {
            b.feed(DomainEvent::WindowMoved { id, frame: r, at_ms: 10 });
        }
        // Scrolled 150 px: column 1 peeks in at the left, column 4 at the right.
        b.pointer(PointerInput::Wheel { shift: false, horizontal: true, delta: 50 });
        b.pointer(PointerInput::Wheel { shift: false, horizontal: true, delta: 50 });
        b.pointer(PointerInput::Wheel { shift: false, horizontal: true, delta: 50 });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            if let PlacementIntent::Batch(batch) = i {
                for e in batch.entries() {
                    if let Target::MoveAndSize(r) = e.target {
                        self.rects.retain(|(id, _)| *id != e.id);
                        self.rects.push((e.id, r));
                    }
                }
            }
        }
        out
    }

    fn pointer(&mut self, input: PointerInput) -> Vec<PlacementIntent> {
        self.now += 1;
        self.feed(DomainEvent::Pointer { input, at_ms: self.now })
    }

    fn move_to(&mut self, (x, y): (f64, f64)) -> Vec<PlacementIntent> {
        self.pointer(PointerInput::Moved { x, y })
    }

    fn down(&mut self) -> Vec<PlacementIntent> {
        self.pointer(PointerInput::Button { button: MouseButton::Left, down: true })
    }

    fn up(&mut self) -> Vec<PlacementIntent> {
        self.pointer(PointerInput::Button { button: MouseButton::Left, down: false })
    }

    fn tick(&mut self, ms: u64) -> Vec<PlacementIntent> {
        self.now += ms;
        self.feed(DomainEvent::Tick { at_ms: self.now })
    }

    /// The pointer pressed on the focused window, at `from`, and dragged to `to`.
    fn carry(&mut self, from: (f64, f64), to: (f64, f64)) -> Vec<PlacementIntent> {
        self.move_to(from);
        self.down();
        self.move_to(to)
    }

    fn x_of(&self, id: u64) -> f64 {
        self.rects.iter().find(|(w, _)| *w == WindowId(id)).expect("a placed window").1.x
    }

    /// A load known to the model, carried off the bar and over the strip.
    fn known(&mut self) {
        let now = self.now;
        self.feed(DomainEvent::ContentDrag {
            event: ContentDragEvent::Enter { monitor: MON, shelvable: false },
            at_ms: now,
        });
        self.feed(DomainEvent::ContentDrag { event: ContentDragEvent::Leave { monitor: MON }, at_ms: now });
    }

    /// A known load at `x` with the delay waited out; how far window 3 went left in `ms` more.
    fn travelled(&mut self, x: f64, ms: u64) -> f64 {
        self.known();
        self.move_to((x, 400.0));
        self.tick(1);
        self.tick(100);
        let before = self.x_of(3);
        for _ in 0..ms / 10 {
            self.tick(10);
        }
        before - self.x_of(3)
    }
}

fn scrolled(out: &[PlacementIntent]) -> bool {
    out.iter().any(|i| matches!(i, PlacementIntent::Batch(_)))
}

const MID: (f64, f64) = (600.0, 400.0);
/// Inside the band, past the margin: the outermost pixel of the screen scrolls too.
const EDGE: f64 = 1199.9;

#[test]
fn nothing_scrolls_before_the_delay() {
    let mut b = Bench::new(false);
    b.known();
    b.move_to((EDGE, 400.0));
    b.tick(1);
    assert!(!scrolled(&b.tick(50)), "inside the delay");
    assert!(scrolled(&b.tick(60)), "the delay has passed");
}

#[test]
fn the_speed_ramps_to_1500_px_a_second_at_the_edge() {
    let at_edge = Bench::new(false).travelled(EDGE, 100);
    assert!((at_edge - 150.0).abs() < 2.0, "{at_edge}");
    let half = Bench::new(false).travelled(1185.0, 100);
    assert!((half - 75.0).abs() < 2.0, "{half}");
}

#[test]
fn the_left_band_scrolls_the_other_way() {
    assert!(Bench::new(false).travelled(0.1, 100) < -100.0);
}

#[test]
fn the_band_is_30_px_from_the_monitor_edge_not_the_margin() {
    // 35 px in is past the band; the strip's margin (8 px) does not move it.
    assert_eq!(Bench::new(false).travelled(1165.0, 100), 0.0);
}

#[test]
fn leaving_the_band_stops_the_scroll() {
    let mut b = Bench::new(false);
    assert!(b.travelled(EDGE, 100) > 0.0);
    b.move_to(MID);
    b.tick(10);
    let at = b.x_of(3);
    b.tick(100);
    assert_eq!(b.x_of(3), at);
    // A second visit starts its own delay.
    b.move_to((EDGE, 400.0));
    b.tick(1);
    assert!(!scrolled(&b.tick(50)));
}

#[test]
fn the_drag_end_settles_on_a_column_snap() {
    let mut b = Bench::new(false);
    b.travelled(EDGE, 220);
    b.up();
    // A column stands flush with the area's left edge or its right one.
    let flush = b.rects.iter().any(|(_, r)| (r.x - 8.0).abs() < 0.5 || (r.x + r.w - 1192.0).abs() < 0.5);
    assert!(flush, "{:?}", b.rects);
}

#[test]
fn the_settle_carries_the_release_velocity() {
    let mut fast = Bench::new(false);
    fast.travelled(EDGE, 30);
    fast.up();
    let mut slow = Bench::new(false);
    slow.travelled(EDGE, 30);
    slow.move_to(MID);
    slow.tick(10);
    slow.up();
    assert!(fast.x_of(1) < slow.x_of(1), "{} vs {}", fast.x_of(1), slow.x_of(1));
}

#[test]
fn a_drag_that_never_scrolled_changes_nothing_at_its_end() {
    let mut b = Bench::new(false);
    b.known();
    b.move_to(MID);
    b.tick(200);
    assert!(!scrolled(&b.up()));
}

#[test]
fn a_guess_drives_nothing_unless_the_switch_is_on() {
    let mut off = Bench::new(false);
    off.carry(MID, (EDGE, 400.0));
    off.tick(1);
    off.tick(100);
    assert!(!off.layout.content_drag_open());
    assert!(!scrolled(&off.tick(100)));

    let mut on = Bench::new(true);
    on.carry(MID, (EDGE, 400.0));
    on.tick(1);
    on.tick(100);
    assert!(on.layout.content_drag_open());
    assert!(scrolled(&on.tick(100)));
}

#[test]
fn a_press_that_moved_less_than_eight_pixels_is_no_guess() {
    let mut b = Bench::new(true);
    b.move_to((EDGE - 5.0, 400.0));
    b.down();
    b.move_to((EDGE, 400.0));
    assert!(!b.layout.content_drag_open());
}

#[test]
fn a_title_bar_drag_frame_and_an_overview_gesture_are_no_load() {
    let mut b = Bench::new(true);
    let now = b.now;
    b.feed(DomainEvent::DragStarted { id: WindowId(1), at_ms: now });
    b.carry(MID, (EDGE, 400.0));
    assert!(!b.layout.content_drag_open());
    let mut b = Bench::new(true);
    b.layout.toggle_overview(50);
    b.carry(MID, (400.0, 500.0));
    assert!(!b.layout.content_drag_open());
}

#[test]
fn releasing_the_button_closes_the_guess() {
    let mut b = Bench::new(true);
    b.carry(MID, (EDGE, 400.0));
    b.up();
    assert!(!b.layout.content_drag_open());
}

/// A drag frame of window 1 opened, the pointer pushed into the right band, the delay waited out.
fn frame_at_edge(b: &mut Bench) -> bool {
    let now = b.now;
    b.feed(DomainEvent::DragStarted { id: WindowId(1), at_ms: now });
    b.move_to((EDGE, 400.0));
    b.tick(1);
    b.tick(100);
    scrolled(&b.tick(100))
}

#[test]
fn a_tiled_windows_drag_frame_in_the_band_scrolls_and_settles() {
    let mut b = Bench::new(false);
    assert!(frame_at_edge(&mut b));
    let moved = b.x_of(3);
    let out = b.feed(DomainEvent::DragEnded { id: WindowId(1), cause: DragEndCause::MoveSizeEnd, drop_point: (EDGE, 400.0), at_ms: b.now + 1 });
    assert!(scrolled(&out));
    let flush = b.rects.iter().any(|(_, r)| (r.x - 8.0).abs() < 0.5 || (r.x + r.w - 1192.0).abs() < 0.5);
    assert!(flush, "{moved} {:?}", b.rects);
}

#[test]
fn a_floating_windows_drag_frame_at_the_edge_scrolls_nothing() {
    let mut b = Bench::new(false);
    // The focused window (1) leaves the strip for the floating layer.
    let now = b.now;
    let chord = (0..16u32)
        .flat_map(|m| (0..=0xFFu32).map(move |v| Chord { vk: v, modifiers: m }))
        .find(|c| b.layout.bindings().action(*c) == Some(Action::ToggleWindowFloating))
        .expect("bound");
    b.feed(DomainEvent::Key { chord, at_ms: now });
    assert!(!frame_at_edge(&mut b));
}
