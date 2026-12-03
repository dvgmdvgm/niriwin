//! Overview from a content drag: overview, however opened, takes the load; holding over a tile or an empty row lands there (the landing that closes
//! overview in the same turn); releasing over the picture drops nothing. Only
//! `DomainEvent`s in; intents and the published picture (`Layout::overview_rows`) out.

use std::collections::BTreeMap;

use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::bar::Zone;
use niriwin::model::config::Config;
use niriwin::model::events::{
    Chord, ContentDragEvent, DomainEvent, MonitorDesc, MouseButton, PointerInput, ZoneSpot,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::VK_ESCAPE;
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::overview::{LandPhase, Row};

const MON: MonitorId = MonitorId(1);
const RING: u64 = 800;
const BLINKS: u64 = 900;
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    zones: Vec<Zone>,
}

impl Bench {
    /// Seven columns, `focus` focused, settled; a load already on the bar.
    fn new(focus: u64, edit: impl FnOnce(&mut Config)) -> Bench {
        let mut b = Bench::quiet(focus, edit);
        b.feed(DomainEvent::ContentDrag {
            event: ContentDragEvent::Enter { monitor: MON, shelvable: false },
            at_ms: 20,
        });
        b
    }

    /// The same, with no load anywhere yet.
    fn quiet(focus: u64, edit: impl FnOnce(&mut Config)) -> Bench {
        let mut b = Bench { layout: Layout::new(64), placed: BTreeMap::new(), zones: Vec::new() };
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
        c.content_drag.shelf = true; // the one bar zone left; a bar with none does not see the load
        edit(&mut c);
        b.feed(DomainEvent::Configured { config: Box::new(c), at_ms: 1 });
        for i in 1..=7u64 {
            b.feed(DomainEvent::WindowObserved {
                attrs: attrs(i),
                frame: Rect::new(300.0 * i as f64, 100.0, 400.0, 600.0),
                minimized: false,
                monitor: MON,
                at_ms: i,
            });
        }
        b.settle(10);
        b.feed(DomainEvent::FocusObserved { id: WindowId(focus), monitor: MON, has_owner: false, at_ms: 11 });
        b.settle(12);
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            match i {
                PlacementIntent::Batch(batch) => {
                    for e in batch.entries() {
                        self.placed.insert(e.id, e.target);
                    }
                }
                PlacementIntent::Bar(s) => self.zones = s.zones.clone(),
                _ => {}
            }
        }
        out
    }

    fn settle(&mut self, at_ms: u64) {
        let ids: Vec<WindowId> = self.placed.keys().copied().collect();
        for id in ids {
            let frame = match self.placed[&id] {
                Target::MoveAndSize(r) => r,
                Target::MoveOnly { x, y } => Rect::new(x, y, 400.0, 600.0),
            };
            self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
        }
    }

    fn over(&mut self, spot: Option<ZoneSpot>, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::ContentDrag {
            event: ContentDragEvent::Over { monitor: MON, spot },
            at_ms,
        })
    }

    fn move_to(&mut self, (x, y): (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Pointer { input: PointerInput::Moved { x, y }, at_ms })
    }

    fn tick(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Tick { at_ms })
    }

    fn up(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Pointer {
            input: PointerInput::Button { button: MouseButton::Left, down: false },
            at_ms,
        })
    }

    fn rect(&self, id: u64) -> Rect {
        match self.placed[&WindowId(id)] {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, 400.0, 600.0),
        }
    }

    fn rows(&self) -> Vec<Row> {
        self.layout.overview_rows()
    }

    /// Open overview as the chord does, the load then off the bar.
    fn open(&mut self) -> Vec<PlacementIntent> {
        let out = self.layout.toggle_overview(100);
        self.settle(101);
        self.over(None, 600);
        out
    }

    /// Hold the load at `p` from `t` through the whole ring (2 x 400) and the three blinks.
    fn rest_at(&mut self, p: (f64, f64), t: u64) -> Vec<PlacementIntent> {
        self.move_to(p, t);
        self.tick(t + RING + BLINKS)
    }

    fn phase(&self) -> Option<LandPhase> {
        self.layout.overview_landing().map(|l| l.phase)
    }
}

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
        identity: Identity {
            class: Some("Window".to_string()),
            exe: Some(r"C:\w.exe".to_string()),
            title: Some(String::new()),
        },
    }
}

fn centre(r: Rect) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn focuses(out: &[PlacementIntent]) -> usize {
    out.iter().filter(|i| matches!(i, PlacementIntent::Focus { .. })).count()
}

fn scrolled(out: &[PlacementIntent]) -> bool {
    out.iter().any(|i| matches!(i, PlacementIntent::Batch(_)))
}

/// The tile of window `id` in the overview picture.
fn tile(rows: &[Row], id: u64) -> Rect {
    rows.iter()
        .flat_map(|r| r.columns.iter().flat_map(|c| c.tiles.iter()))
        .find(|t| t.id == WindowId(id))
        .expect("in the picture")
        .rect
}

#[test]
fn a_load_held_on_the_bar_opens_no_overview_and_has_no_overview_zone() {
    let mut b = Bench::new(3, |_| {});
    assert!(b.zones.iter().all(|z| z.spot == ZoneSpot::Shelf), "{:?}", b.zones);
    b.over(None, 100);
    b.over(None, 5_000);
    b.tick(6_000);
    assert!(!b.layout.overview_open());
}

#[test]
fn holding_a_tile_closes_overview_on_that_window() {
    let mut b = Bench::new(1, |_| {});
    b.open();
    let far = (1..=7u64).find(|i| b.rect(*i).x >= 1200.0).expect("a column off screen");
    let p = centre(tile(&b.rows(), far));
    b.move_to(p, 700);
    assert!(b.layout.overview_open(), "not yet the hold time");
    let out = b.tick(700 + RING + BLINKS);
    assert!(!b.layout.overview_open(), "{out:?}");
    assert_eq!(focuses(&out), 0, "the foreground stays still during the drag: {out:?}");
    b.settle(1101);

    // The very scroll that focusing the column would have made.
    let mut twin = Bench::new(1, |_| {});
    twin.feed(DomainEvent::FocusObserved { id: WindowId(far), monitor: MON, has_owner: false, at_ms: 50 });
    twin.settle(60);
    assert_eq!(b.rect(far), twin.rect(far));
}

#[test]
fn holding_an_empty_row_lands_on_that_workspace() {
    let mut b = Bench::new(3, |_| {});
    b.open();
    let rows = b.rows();
    let empty = rows.iter().find(|r| r.columns.is_empty()).expect("an empty workspace row");
    let ws = empty.workspace;
    b.move_to(centre(empty.rect), 700);
    assert!(matches!(b.phase(), Some(LandPhase::Ring(_))));
    b.tick(700 + RING);
    assert_eq!(b.phase(), Some(LandPhase::Blink(0)));
    b.tick(700 + RING + BLINKS);
    assert!(!b.layout.overview_open());
    b.layout.toggle_overview(2000);
    let sel = b.rows().into_iter().find(|r| r.selected).expect("a selected row");
    assert_eq!(sel.workspace, ws);
}

#[test]
fn niris_hold_shows_nothing_and_lands_after_750_ms() {
    let mut b = Bench::new(1, |c| c.overview_load_hold = niriwin::model::config::LoadHold::Niri);
    b.open();
    let rows = b.rows();
    b.move_to(centre(tile(&rows, 2)), 700);
    b.tick(700 + 300);
    assert_eq!(b.phase(), None, "no ring, no blinks");
    b.tick(700 + 749);
    assert!(b.layout.overview_open());
    b.tick(700 + 750);
    assert!(!b.layout.overview_open());
}

#[test]
fn leaving_a_tile_resets_the_hold() {
    let mut b = Bench::new(1, |_| {});
    b.open();
    let rows = b.rows();
    let (a, c) = (centre(tile(&rows, 1)), centre(tile(&rows, 2)));
    b.move_to(a, 700);
    b.move_to(c, 900);
    b.tick(700 + RING + BLINKS);
    assert!(b.layout.overview_open(), "the clock restarted at 900");
    b.tick(900 + RING + BLINKS);
    assert!(!b.layout.overview_open());
}

#[test]
fn a_pointer_resting_on_a_tile_at_open_never_lands() {
    let mut b = Bench::new(1, |_| {});
    b.layout.toggle_overview(50);
    let p = centre(tile(&b.rows(), 5));
    b.layout.toggle_overview(60);
    b.move_to(p, 70);
    b.layout.toggle_overview(80);
    for t in (700..8000).step_by(100) {
        b.tick(t);
    }
    assert!(b.layout.overview_open());
    assert!(b.phase().is_none());
}

#[test]
fn a_hold_fills_a_ring_then_blinks_three_times_then_lands() {
    let mut b = Bench::new(1, |_| {});
    b.open();
    let p = centre(tile(&b.rows(), 2));
    b.move_to(p, 700);
    assert!(matches!(b.phase(), Some(LandPhase::Ring(f)) if f == 0.0), "{:?}", b.phase());
    b.tick(700 + 400);
    assert!(matches!(b.phase(), Some(LandPhase::Ring(f)) if (f - 0.5).abs() < 1e-9), "{:?}", b.phase());
    b.tick(700 + RING);
    assert_eq!(b.phase(), Some(LandPhase::Blink(0)));
    // Discrete steps: on, off, on, off, on, off.
    for step in 1..6u8 {
        b.tick(700 + RING + 150 * u64::from(step));
        assert_eq!(b.phase(), Some(LandPhase::Blink(step)));
    }
    assert!(b.layout.overview_open());
    b.tick(700 + RING + BLINKS);
    assert!(!b.layout.overview_open());
    assert!(b.phase().is_none());
}

#[test]
fn leaving_during_the_ring_or_the_blinks_cancels_and_a_new_tile_restarts_the_ring() {
    let mut b = Bench::new(1, |_| {});
    b.open();
    let rows = b.rows();
    let (a, c) = (centre(tile(&rows, 1)), centre(tile(&rows, 2)));
    b.move_to(a, 700);
    b.tick(700 + 500);
    b.move_to(c, 700 + 600);
    assert!(matches!(b.phase(), Some(LandPhase::Ring(f)) if f == 0.0), "{:?}", b.phase());
    b.tick(1300 + RING + 300);
    assert!(matches!(b.phase(), Some(LandPhase::Blink(_))));
    b.move_to(a, 1300 + RING + 400);
    assert!(matches!(b.phase(), Some(LandPhase::Ring(f)) if f == 0.0));
    b.move_to((5.0, 5.0), 1300 + RING + 500);
    b.tick(9000);
    assert!(b.layout.overview_open());
    assert!(b.phase().is_none());
}

#[test]
fn a_release_over_the_picture_drops_nothing_and_closes_overview() {
    let mut b = Bench::new(1, |_| {});
    b.open();
    let p = centre(tile(&b.rows(), 5));
    b.move_to(p, 700);
    let out = b.up(710);
    assert!(!b.layout.overview_open());
    assert!(!b.layout.content_drag_open());
    assert_eq!(focuses(&out), 0, "{out:?}");
    assert!(!scrolled(&out), "{out:?}");
}

#[test]
fn helper_focus_is_withheld_even_with_the_keyboard_switch_off() {
    let mut b = Bench::new(1, |c| c.content_drag.keyboard = false);
    b.open();
    let far = (1..=7u64).find(|i| b.rect(*i).x >= 1200.0).expect("a column off screen");
    b.move_to(centre(tile(&b.rows(), far)), 700);
    let out = b.tick(700 + RING + BLINKS);
    assert!(!b.layout.overview_open(), "{out:?}");
    assert_eq!(focuses(&out), 0, "the landing's focus waits for the drop: {out:?}");
}

#[test]
fn a_release_of_a_known_load_over_a_user_opened_overview_closes_it() {
    let mut b = Bench::new(1, |_| {});
    b.layout.toggle_overview(50);
    assert!(b.layout.overview_open());
    let out = b.up(710);
    assert!(!b.layout.overview_open(), "{out:?}");
    assert!(!b.layout.content_drag_open());
}

#[test]
fn esc_with_both_open_closes_overview_and_the_drag() {
    let mut b = Bench::new(1, |_| {});
    b.open();
    let out = b.feed(DomainEvent::Key { chord: Chord { vk: VK_ESCAPE, modifiers: 0 }, at_ms: 700 });
    assert!(!b.layout.overview_open());
    assert!(!b.layout.content_drag_open());
    assert_eq!(focuses(&out), 0);
    assert!(!scrolled(&out));
}

fn pan_tick(b: &mut Bench, at_ms: u64) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::PanTick { at_ms })
}

#[test]
fn a_load_in_the_bottom_band_scrolls_the_shown_workspace() {
    let mut b = Bench::new(1, |_| {});
    b.open();
    let before = tile(&b.rows(), 1).y;
    b.move_to((600.0, 885.0), 700);
    pan_tick(&mut b, 700 + 150);
    pan_tick(&mut b, 700 + 300);
    assert!(tile(&b.rows(), 1).y < before, "{} -> {}", before, tile(&b.rows(), 1).y);
}

#[test]
fn a_load_in_the_right_band_scrolls_the_row_under_it() {
    let mut b = Bench::new(1, |_| {});
    b.open();
    let before = tile(&b.rows(), 4).x;
    let y = centre(tile(&b.rows(), 4)).1;
    b.move_to((1185.0, y), 700);
    pan_tick(&mut b, 700 + 150);
    pan_tick(&mut b, 700 + 300);
    assert!(tile(&b.rows(), 4).x < before, "{} -> {}", before, tile(&b.rows(), 4).x);
}

#[test]
fn the_ring_restarts_when_scrolling_puts_another_tile_under_the_pointer() {
    let mut b = Bench::new(1, |_| {});
    b.open();
    // The right band pans the row under the pointer sideways: tiles slide under it.
    let y = centre(tile(&b.rows(), 4)).1;
    b.move_to((1185.0, y), 700);
    b.tick(700 + 100);
    let Some(LandPhase::Ring(f)) = b.phase() else { panic!("{:?}", b.phase()) };
    assert!(f > 0.0);
    for t in (150..=900).step_by(150) {
        pan_tick(&mut b, 700 + t);
    }
    assert!(matches!(b.phase(), Some(LandPhase::Ring(g)) if g < 900.0 / RING as f64), "{:?}", b.phase());
}

#[test]
fn the_source_taking_the_foreground_back_does_not_undo_the_landing() {
    // Overview held the foreground and hands it back to the window it took it from - the
    // drag's own source. That is no new activation: the strip stays on the landing.
    let mut b = Bench::new(1, |_| {});
    b.open();
    let far = (1..=7u64).find(|i| b.rect(*i).x >= 1200.0).expect("a column off screen");
    b.move_to(centre(tile(&b.rows(), far)), 700);
    b.tick(700 + RING + BLINKS);
    assert!(!b.layout.overview_open());
    b.settle(1101);
    let landed = b.rect(far);
    let out = b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 1_200 });
    assert!(!scrolled(&out), "the strip does not go back to the source: {out:?}");
    assert_eq!(b.rect(far), landed);
    // And the drop still focuses what is under the pointer, as outside overview.
    b.feed(DomainEvent::ContentDrag { event: ContentDragEvent::Leave { monitor: MON }, at_ms: 1_250 });
    b.move_to(centre(landed), 1_300);
    let out = b.up(1_400);
    assert_eq!(focuses(&out), 1, "{out:?}");
}

#[test]
fn another_window_activating_during_the_drag_is_still_followed() {
    let mut b = Bench::new(1, |_| {});
    let far = (1..=7u64).find(|i| b.rect(*i).x >= 1200.0).expect("a column off screen");
    let out = b.feed(DomainEvent::FocusObserved { id: WindowId(far), monitor: MON, has_owner: false, at_ms: 100 });
    assert!(scrolled(&out), "a fresh activation is reality's own: {out:?}");
}

#[test]
fn a_load_first_seen_by_overview_is_known_and_lands_as_from_the_bar() {
    let mut b = Bench::quiet(1, |_| {});
    b.layout.toggle_overview(50);
    assert!(!b.layout.content_drag_open());
    b.feed(DomainEvent::ContentDrag { event: ContentDragEvent::Witness { monitor: MON }, at_ms: 60 });
    assert!(b.layout.content_drag_open());
    let far = (1..=7u64).find(|i| b.rect(*i).x >= 1200.0).expect("a column off screen");
    b.rest_at(centre(tile(&b.rows(), far)), 700);
    assert!(!b.layout.overview_open());
}

#[test]
fn a_release_over_the_picture_of_a_witnessed_load_drops_nothing() {
    let mut b = Bench::quiet(1, |_| {});
    b.layout.toggle_overview(50);
    b.feed(DomainEvent::ContentDrag { event: ContentDragEvent::Witness { monitor: MON }, at_ms: 60 });
    b.move_to(centre(tile(&b.rows(), 5)), 700);
    let out = b.up(710);
    assert!(!b.layout.overview_open());
    assert!(!b.layout.content_drag_open());
    assert_eq!(focuses(&out), 0, "{out:?}");
    assert!(!scrolled(&out), "{out:?}");
}
