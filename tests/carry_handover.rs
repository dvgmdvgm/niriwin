//! One scene, stage 5: a window carried by the strip's drag frame that reaches overview (the hot
//! corner, or the chord with the button still down) continues there as an overview carry.
//! Through `Layout`'s seam only: events in as the shell sends them, overlay hints, placements and
//! opacity intents out; nothing asserted on the carry itself.

use std::collections::BTreeMap;

use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_MAXIMIZEBOX, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{DomainEvent, DragEndCause, MonitorDesc, MouseButton, OverlayEvent, OverlaySurface, PointerInput, PointerPhase};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{DragLevel, OverlayHint, PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::overview::Row;

const A: MonitorId = MonitorId(1);
const B: MonitorId = MonitorId(2);
const RA: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
const RB: Rect = Rect::new(1200.0, 0.0, 800.0, 600.0);
const F: Rect = Rect::new(700.0, 300.0, 300.0, 200.0);
const RULES: &str = "[[window-rule]]\nfloating = true\nmatch = { class-equals = \"Flt\" }\n[[window-rule]]\nfloating = true\nsticky = true\nmatch = { class-equals = \"Stk\" }\n";

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    overlay: BTreeMap<MonitorId, Vec<OverlayHint>>,
    opacity: Vec<(u64, DragLevel)>,
    pins: Vec<(u64, bool)>,
    t: u64,
    who: u64,
}

fn attrs(id: u64) -> WindowAttrs {
    attrs_of(id, "Plain")
}

fn attrs_of(id: u64, class: &str) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style: WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZEBOX,
        ex_style: 0,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: Identity { class: Some(class.to_string()), ..Default::default() },
    }
}

fn centre(r: Rect) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1.5
}

impl Bench {
    /// Windows 1..=3, one column each, on monitor A (and B too when `two`).
    fn new(two: bool) -> Bench {
        Bench::make(two, "")
    }

    /// As `new`, with a float (window 4, class `Flt`) and a rule-sticky float (window 5, class `Stk`) on A.
    fn floats(two: bool) -> Bench {
        let mut b = Bench::make(two, RULES);
        for (id, class) in [(4, "Flt"), (5, "Stk")] {
            b.feed(DomainEvent::WindowObserved { attrs: attrs_of(id, class), frame: F, minimized: false, monitor: A, at_ms: id });
        }
        b
    }

    fn make(two: bool, config: &str) -> Bench {
        let mut b = Bench { layout: Layout::new(64), placed: BTreeMap::new(), overlay: BTreeMap::new(), opacity: Vec::new(), pins: Vec::new(), t: 10, who: 3 };
        if !config.is_empty() {
            b.layout.configure(&Config::parse(config), &[]);
        }
        let m = |id, bounds: Rect| MonitorDesc { id, bounds, work_area: bounds, scale: 1.0, primary: id == A, key: None };
        let (monitors, desktop) = if two { (vec![m(A, RA), m(B, RB)], RA.union(RB)) } else { (vec![m(A, RA)], RA) };
        b.feed(DomainEvent::Topology { monitors, desktop, at_ms: 0 });
        for i in 1..=3u64 {
            b.feed(DomainEvent::WindowObserved { attrs: attrs(i), frame: Rect::new(i as f64 * 10.0, 100.0, 300.0, 300.0), minimized: false, monitor: A, at_ms: i });
        }
        b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: A, has_owner: false, at_ms: 100 });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            match i {
                PlacementIntent::Batch(b) => b.entries().iter().for_each(|e| {
                    self.placed.insert(e.id, e.target);
                }),
                PlacementIntent::Overlay { monitor, hints } => {
                    self.overlay.insert(*monitor, hints.clone());
                    // The thumbnail's flight lands at once, as the shell reports it.
                    for h in hints {
                        if let OverlayHint::DragFlight { id, .. } = h {
                            self.layout.handle(&DomainEvent::DragFlightSettled { id: *id, at_ms: 0 });
                        }
                    }
                }
                PlacementIntent::DragOpacity { id, level } => self.opacity.push((id.0, *level)),
                PlacementIntent::PinWindow { id, pinned } => self.pins.push((id.0, *pinned)),
                _ => {}
            }
        }
        out
    }

    fn tick(&mut self) -> u64 {
        self.t += 10;
        self.t
    }

    fn rect(&self, id: u64) -> Rect {
        match self.placed[&WindowId(id)] {
            Target::MoveAndSize(r) => r,
            other => panic!("{other:?}"),
        }
    }

    fn pointer(&mut self, at: (f64, f64)) {
        let at_ms = self.tick();
        self.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: at.0, y: at.1 }, at_ms });
    }

    /// Window `id` taken by its title bar at (`x`, `y`) and carried past the lift.
    fn carry(&mut self, id: u64) {
        self.who = id;
        let r = if id >= 4 { F } else { self.rect(id) };
        let at = (r.x + 100.0 + r.w / 2.0, r.y + r.h / 2.0);
        let at_ms = self.tick();
        self.feed(DomainEvent::DragStarted { id: WindowId(id), at_ms });
        self.pointer(at);
        let at_ms = self.tick();
        self.feed(DomainEvent::WindowObserved { attrs: attrs_of(id, match id { 4 => "Flt", 5 => "Stk", _ => "Plain" }), frame: Rect::new(r.x + 100.0, r.y, r.w, r.h), minimized: false, monitor: A, at_ms });
    }

    fn corner(&mut self) {
        self.pointer((0.0, 0.0));
        let at_ms = self.tick();
        self.feed(DomainEvent::Cursor { at: (0.0, 0.0), fullscreen: vec![], at_ms });
    }

    fn chord(&mut self) {
        let at_ms = self.tick();
        self.layout.toggle_overview(at_ms).into_iter().for_each(|i| self.note(i));
    }

    fn note(&mut self, i: PlacementIntent) {
        match i {
            PlacementIntent::Overlay { monitor, hints } => {
                self.overlay.insert(monitor, hints);
            }
            PlacementIntent::DragOpacity { id, level } => self.opacity.push((id.0, level)),
            PlacementIntent::PinWindow { id, pinned } => self.pins.push((id.0, pinned)),
            PlacementIntent::Batch(b) => b.entries().iter().for_each(|e| {
                self.placed.insert(e.id, e.target);
            }),
            _ => {}
        }
    }

    fn end(&mut self, cause: DragEndCause, at: (f64, f64)) -> Vec<PlacementIntent> {
        let at_ms = self.tick();
        self.feed(DomainEvent::DragEnded { id: WindowId(self.who), cause, drop_point: at, at_ms })
    }

    fn rows(&self) -> Vec<Row> {
        self.layout.overview_rows()
    }

    fn row(&self, monitor: MonitorId, workspace: usize) -> Row {
        self.rows().into_iter().find(|r| r.monitor == monitor && r.workspace == workspace).expect("a row")
    }

    /// The drag thumbnail on `monitor`: `(w, h, grip, floating)`.
    fn thumb(&self, monitor: MonitorId) -> Option<(f64, f64, (f64, f64), bool)> {
        self.overlay.get(&monitor)?.iter().find_map(|h| match h {
            OverlayHint::DragThumbnail { w, h, grip, floating, .. } => Some((*w, *h, *grip, *floating)),
            _ => None,
        })
    }

    /// The insert hint (seam or join) anywhere, and whether it is a join.
    fn hint(&self) -> Option<(Rect, bool)> {
        self.overlay.values().flatten().find_map(|h| match h {
            OverlayHint::InsertionSeam { rect } => Some((*rect, false)),
            OverlayHint::JoinBar { rect } => Some((*rect, true)),
            _ => None,
        })
    }

    fn window_ids(&self, monitor: MonitorId, workspace: usize) -> Vec<Vec<u64>> {
        self.row(monitor, workspace).columns.iter().map(|c| c.tiles.iter().map(|t| t.id.0).collect()).collect()
    }

    fn close(&mut self) {
        self.chord();
        let at_ms = self.tick();
        for m in [A, B] {
            self.feed(DomainEvent::OverviewArrived { monitor: m, at_ms });
        }
    }
}

/// What overview itself shows for window 3 taken on its tile: the thumbnail to compare a handover with.
fn own_thumb() -> (f64, f64) {
    let mut b = Bench::new(false);
    b.chord();
    let t = b.row(A, 0).columns[2].tiles[0].rect;
    let (x, y) = centre(t);
    let at_ms = b.tick();
    let ev = |phase, at| DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::Overview, phase, at }, at_ms };
    b.feed(ev(PointerPhase::Down, (x, y)));
    b.feed(ev(PointerPhase::Moved, (x + 17.0, y + 1.0)));
    let (w, h, ..) = b.thumb(A).expect("overview's own thumbnail");
    (w, h)
}

#[test]
fn the_hot_corner_hands_a_carried_window_to_overview_as_a_thumbnail_at_the_rows_zoom() {
    let mut b = Bench::new(false);
    b.carry(3);
    assert!(b.thumb(A).is_none() || !b.layout.overview_open());
    b.corner();
    assert!(b.layout.overview_open());
    let (w, h, grip, floating) = b.thumb(A).expect("the window is in hand in overview");
    let (ow, oh) = own_thumb();
    assert!(near(w, ow) && near(h, oh), "{w}x{h} vs overview's own {ow}x{oh}");
    assert!(!floating && grip.0 > 0.0 && grip.0 < 1.0, "{grip:?}");
}

#[test]
fn the_chord_does_the_same() {
    let mut b = Bench::new(false);
    b.carry(3);
    b.chord();
    let (w, h, ..) = b.thumb(A).expect("in hand");
    let (ow, oh) = own_thumb();
    assert!(near(w, ow) && near(h, oh));
}

#[test]
fn the_insert_hint_follows_the_hand_onto_another_workspaces_row() {
    let mut b = Bench::new(false);
    b.carry(3);
    b.chord();
    let row = b.row(A, 1);
    b.pointer(centre(row.rect));
    let (hint, join) = b.hint().expect("a hint on the row under the hand");
    assert!(!join, "an empty row takes a seam");
    assert!(hint.y >= row.view.y - 1.0 && hint.bottom() <= row.view.bottom() + 1.0, "{hint:?} in {:?}", row.view);
}

#[test]
fn the_hint_holds_20_px_and_joins_in_the_middle_third() {
    let mut b = Bench::new(false);
    b.carry(3);
    b.chord();
    let col = b.row(A, 0).columns[0].rect;
    let y = centre(col).1;
    let x0 = col.x + col.w / 3.0 - 5.0;
    b.pointer((x0, y));
    let (seam, join) = b.hint().expect("hint");
    assert!(!join);
    b.pointer((x0 + 10.0, y));
    assert_eq!(b.hint(), Some((seam, false)), "10 px into the middle third is held");
    b.pointer((x0 + 40.0, y));
    let (_, join) = b.hint().expect("hint");
    assert!(join, "past the hold the middle third joins");
}

#[test]
fn the_edges_scroll_the_rows_and_pan_the_canvas_while_the_carry_is_in_hand() {
    let mut b = Bench::new(false);
    b.carry(3);
    b.chord();
    let before = b.row(A, 0).view.y;
    b.pointer((600.0, 899.0));
    b.feed(DomainEvent::PanTick { at_ms: b.t + 1 });
    b.feed(DomainEvent::PanTick { at_ms: b.t + 400 });
    assert!(b.row(A, 0).view.y < before - 1.0, "the rows scrolled up at the bottom edge");
    let mut c = Bench::new(false);
    for i in 4..=9u64 {
        c.feed(DomainEvent::WindowObserved { attrs: attrs(i), frame: Rect::new(i as f64 * 10.0, 100.0, 300.0, 300.0), minimized: false, monitor: A, at_ms: i });
    }
    c.carry(3);
    c.chord();
    let y = centre(c.row(A, 0).columns[0].rect).1;
    c.pointer((1199.0, y));
    c.feed(DomainEvent::PanTick { at_ms: c.t + 1 });
    c.feed(DomainEvent::PanTick { at_ms: c.t + 400 });
    assert!(c.row(A, 0).pan != 0.0, "the canvas panned at the right edge");
}

/// The hand released over workspace 1's row, the button-up first or the move loop's end first.
fn dropped_on_workspace_1(first: DragEndCause, second: DragEndCause) -> Bench {
    let mut b = Bench::new(false);
    b.carry(3);
    b.chord();
    let at = centre(b.row(A, 1).rect);
    b.pointer(at);
    b.end(first, at);
    b.end(second, at);
    b
}

#[test]
fn a_drop_on_another_workspaces_row_lands_there_at_close_and_overview_stays_open() {
    for (first, second) in [(DragEndCause::ButtonUp, DragEndCause::MoveSizeEnd), (DragEndCause::MoveSizeEnd, DragEndCause::ButtonUp)] {
        let mut b = dropped_on_workspace_1(first, second);
        assert!(b.layout.overview_open(), "overview stays open");
        assert_eq!(b.window_ids(A, 1), vec![vec![3]], "{first:?}/{second:?}: landed on that row");
        assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2]], "and nowhere twice");
        assert_eq!(b.layout.overview_rows().iter().find(|r| r.selected).map(|r| r.workspace), Some(0), "the shown workspace did not change");
        assert!(b.opacity.iter().all(|(id, l)| *id != 3 || *l != DragLevel::Normal), "hidden until close");
        b.close();
        assert_eq!(b.opacity.last(), Some(&(3, DragLevel::Normal)), "shown at close");
        assert!(!b.layout.overview_open());
    }
}

#[test]
fn a_drop_on_another_monitors_row_lands_on_that_monitors_workspace() {
    let mut b = Bench::new(true);
    b.carry(3);
    b.chord();
    let at = centre(b.row(B, 0).rect);
    b.pointer(at);
    b.end(DragEndCause::ButtonUp, at);
    assert!(b.layout.overview_open());
    assert_eq!(b.window_ids(B, 0), vec![vec![3]]);
    assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2]]);
}

#[test]
fn closing_with_the_carry_in_hand_gives_it_back_and_a_strip_drop_lands_as_without_the_round_trip() {
    let run = |round_trip: bool| {
        let mut b = Bench::new(false);
        b.carry(3);
        if round_trip {
            b.chord();
            assert!(b.thumb(A).is_some());
            b.chord();
            assert!(b.thumb(A).is_some(), "still in hand: the strip's thumbnail");
        }
        b.pointer((10.0, 400.0));
        b.end(DragEndCause::ButtonUp, (10.0, 400.0));
        b.end(DragEndCause::MoveSizeEnd, (10.0, 400.0));
        let mut ids: Vec<(u64, i64)> = (1..=3).map(|i| (i, b.rect(i).x.round() as i64)).collect();
        ids.sort_by_key(|(_, x)| *x);
        ids.into_iter().map(|(i, _)| i).collect::<Vec<_>>()
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn the_live_strip_gains_no_vertical_edge_behaviour() {
    let mut b = Bench::new(false);
    b.carry(3);
    let before = (1..=2).map(|i| b.rect(i)).collect::<Vec<_>>();
    for y in [1.0, 899.0] {
        b.pointer((600.0, y));
        b.feed(DomainEvent::PanTick { at_ms: b.t + 1 });
        b.feed(DomainEvent::PanTick { at_ms: b.t + 400 });
    }
    assert!(!b.layout.overview_open());
    assert_eq!((1..=2).map(|i| b.rect(i)).map(|r| r.y).collect::<Vec<_>>(), before.iter().map(|r| r.y).collect::<Vec<_>>());
    let _ = MouseButton::Left;
}


// ---- Ticket 02: abandoning a handed-over carry loses nothing ----

fn esc(b: &mut Bench) -> Vec<PlacementIntent> {
    let at_ms = b.tick();
    b.feed(DomainEvent::Key { chord: niriwin::model::input::chord(0, niriwin::model::input::VK_ESCAPE), at_ms })
}

fn flew(out: &[PlacementIntent], id: u64) -> bool {
    out.iter().any(|i| matches!(i, PlacementIntent::Overlay { hints, .. } if hints.iter().any(|h| matches!(h, OverlayHint::DragFlight { id: f, .. } if f.0 == id))))
}

/// Windows 1-3 in one column, then window `id` carried and handed over.
fn stacked(id: u64) -> Bench {
    let mut b = Bench::new(false);
    // Each next window steps right and is sent into the column on its left (`Win+,`).
    let step = niriwin::model::events::Chord { vk: niriwin::model::input::VK_RIGHT, modifiers: niriwin::model::input::WIN };
    let send = niriwin::model::events::Chord { vk: niriwin::model::input::VK_OEM_COMMA, modifiers: niriwin::model::input::WIN };
    for at_ms in [101, 102] {
        b.feed(DomainEvent::Key { chord: step, at_ms });
        b.feed(DomainEvent::Key { chord: send, at_ms });
    }
    b.carry(id);
    b.chord();
    b
}

/// What the strip holds once overview is closed, read by opening it again.
fn after_close(b: &mut Bench) -> Vec<Vec<u64>> {
    b.chord();
    b.window_ids(A, 0)
}

#[test]
fn esc_puts_a_handed_window_back_alone_in_its_column_and_the_later_end_changes_nothing() {
    let mut b = Bench::new(false);
    b.carry(3);
    b.chord();
    let out = esc(&mut b);
    assert!(b.layout.overview_open(), "Esc with a load in hand does not close overview");
    assert!(flew(&out, 3), "the thumbnail flies home: {out:?}");
    assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2], vec![3]]);
    b.end(DragEndCause::ButtonUp, (10.0, 10.0));
    b.end(DragEndCause::MoveSizeEnd, (10.0, 10.0));
    assert!(b.layout.overview_open());
    assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2], vec![3]]);
    b.close();
    assert_eq!(b.opacity.last(), Some(&(3, DragLevel::Normal)), "shown at close");
    assert_eq!(after_close(&mut b), vec![vec![1], vec![2], vec![3]]);
}

#[test]
fn esc_puts_a_handed_window_back_in_its_slot_of_a_column_of_three() {
    let mut b = stacked(2);
    assert_eq!(b.window_ids(A, 0), vec![vec![1, 3]], "lifted out of the column");
    esc(&mut b);
    assert_eq!(b.window_ids(A, 0), vec![vec![1, 2, 3]]);
    b.pointer((700.0, 400.0));
    assert_eq!(b.window_ids(A, 0), vec![vec![1, 2, 3]], "after pointer");
    b.end(DragEndCause::ButtonUp, (700.0, 400.0));
    assert_eq!(b.window_ids(A, 0), vec![vec![1, 2, 3]], "after first end");
    b.end(DragEndCause::MoveSizeEnd, (700.0, 400.0));
    assert_eq!(b.window_ids(A, 0), vec![vec![1, 2, 3]], "after ends");
    b.close();
    assert_eq!(after_close(&mut b), vec![vec![1, 2, 3]]);
}

#[test]
fn an_end_that_comes_after_esc_and_the_close_changes_nothing() {
    let mut b = Bench::new(false);
    b.carry(3);
    b.chord();
    esc(&mut b);
    b.close();
    b.end(DragEndCause::ButtonUp, (10.0, 400.0));
    b.end(DragEndCause::MoveSizeEnd, (10.0, 400.0));
    assert_eq!(after_close(&mut b), vec![vec![1], vec![2], vec![3]]);
}

#[test]
fn a_release_over_nowhere_puts_the_window_back_the_same_way() {
    let probes: [fn(&Bench) -> (f64, f64); 3] = [
        |b| (b.row(A, 0).rect.x + b.row(A, 0).rect.w / 2.0, (b.row(A, 0).rect.bottom() + b.row(A, 1).rect.y) / 2.0),
        |_| centre(niriwin::model::overview::bar_track(RA)),
        |_| (-30.0, 450.0),
    ];
    for (n, probe) in probes.iter().enumerate() {
        let mut b = stacked(2);
        let at = probe(&b);
        b.pointer(at);
        b.end(DragEndCause::ButtonUp, at);
        b.end(DragEndCause::MoveSizeEnd, at);
        assert!(b.layout.overview_open(), "probe {n}");
        assert_eq!(b.window_ids(A, 0), vec![vec![1, 2, 3]], "probe {n} at {at:?}");
        b.close();
        assert_eq!(after_close(&mut b), vec![vec![1, 2, 3]], "probe {n}");
    }
}

#[test]
fn a_window_that_dies_after_the_handover_leaves_nothing_in_hand() {
    for ended in [false, true] {
        let mut b = Bench::new(false);
        b.carry(3);
        b.chord();
        b.pointer(centre(b.row(A, 0).columns[0].rect));
        assert!(b.hint().is_some());
        if ended {
            let at_ms = b.tick();
            b.feed(DomainEvent::DragEnded { id: WindowId(3), cause: DragEndCause::WindowGone, drop_point: (0.0, 0.0), at_ms });
        }
        let at_ms = b.tick();
        b.feed(DomainEvent::WindowVanished { id: WindowId(3), at_ms });
        assert!(b.thumb(A).is_none(), "no thumbnail");
        assert!(b.hint().is_none(), "no hint");
        assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2]]);
        b.close();
        assert_eq!(after_close(&mut b), vec![vec![1], vec![2]]);
    }
}

#[test]
fn a_timeout_after_the_handover_leaves_the_window_placed_and_normal_at_close() {
    let mut b = stacked(2);
    b.end(DragEndCause::Timeout, (700.0, 400.0));
    assert!(b.layout.overview_open());
    assert_eq!(b.window_ids(A, 0), vec![vec![1, 2, 3]], "put back");
    b.close();
    assert_eq!(after_close(&mut b), vec![vec![1, 2, 3]]);
    assert_eq!(b.opacity.last(), Some(&(2, DragLevel::Normal)), "nothing left hidden");
}


// ---- Ticket 03: the target, the flips, floats, sticky and a quick flick cross the handover ----

use MouseButton::{Middle, Right};

impl Bench {
    fn press(&mut self, button: MouseButton) {
        let at_ms = self.tick();
        self.feed(DomainEvent::Pointer { input: PointerInput::Button { button, down: true }, at_ms });
    }

    /// `(floating, sticky)` of the thumbnail on A.
    fn frame_kind(&self) -> (bool, bool) {
        self.overlay[&A]
            .iter()
            .find_map(|h| match h {
                OverlayHint::DragThumbnail { floating, sticky, .. } => Some((*floating, *sticky)),
                _ => None,
            })
            .expect("a thumbnail")
    }

    /// The floats of a row as `(id, rect)`.
    fn float_tiles(&self, monitor: MonitorId, workspace: usize) -> Vec<(u64, Rect)> {
        self.row(monitor, workspace).floats.iter().map(|t| (t.id.0, t.rect)).collect()
    }

    /// Window `id` pressed at its centre, the drag frame open, nothing moved yet.
    fn pressed(&mut self, id: u64) {
        self.who = id;
        let r = self.rect(id);
        self.pointer(centre(r));
        let at_ms = self.tick();
        self.feed(DomainEvent::DragStarted { id: WindowId(id), at_ms });
    }
}

#[test]
fn a_right_or_middle_press_before_the_handover_frames_the_thumbnail_by_it() {
    for (button, kind) in [(Right, (true, false)), (Middle, (true, true))] {
        let mut b = Bench::new(false);
        b.carry(3);
        b.press(button);
        b.chord();
        assert_eq!(b.frame_kind(), kind, "{button:?}");
    }
}

#[test]
fn a_right_and_a_middle_press_after_the_handover_flip_and_pin_it_as_in_overview() {
    let mut b = Bench::new(false);
    b.carry(3);
    b.chord();
    assert_eq!(b.frame_kind(), (false, false));
    b.press(Right);
    assert_eq!(b.frame_kind(), (true, false), "the right press aims it at the layer");
    b.press(Right);
    assert_eq!(b.frame_kind(), (false, false), "and back");
    b.press(Middle);
    assert_eq!(b.frame_kind(), (true, true), "the middle press aims it at sticky");
    b.press(Middle);
    assert_eq!(b.frame_kind(), (true, false), "and off it, to the layer");
}

#[test]
fn aimed_at_the_layer_and_dropped_on_another_workspaces_row_it_lands_there_under_the_hand_by_its_grip() {
    let mut b = Bench::new(false);
    b.carry(3);
    b.chord();
    b.press(Right);
    let (_, _, grip, _) = b.thumb(A).expect("in hand");
    let at = centre(b.row(A, 1).rect);
    b.pointer(at);
    b.end(DragEndCause::ButtonUp, at);
    b.end(DragEndCause::MoveSizeEnd, at);
    assert!(b.window_ids(A, 1).is_empty(), "not on the strip");
    let floats = b.float_tiles(A, 1);
    let [(3, t)] = floats.as_slice() else { panic!("{floats:?}") };
    let held = ((at.0 - t.x) / t.w, (at.1 - t.y) / t.h);
    assert!(near(held.0 * 100.0, grip.0 * 100.0), "{held:?} vs {grip:?}");
    b.close();
    assert_eq!(b.opacity.last(), Some(&(3, DragLevel::Normal)));
    b.chord();
    assert_eq!(b.float_tiles(A, 1).len(), 1, "still there after the round trip");
    assert!(b.float_tiles(A, 0).is_empty());
}

#[test]
fn aimed_at_sticky_and_dropped_on_another_monitors_row_it_lands_there_and_is_pinned_once_at_close() {
    let mut b = Bench::new(true);
    b.carry(3);
    b.chord();
    b.press(Middle);
    let (_, _, grip, _) = b.thumb(A).expect("in hand");
    let at = centre(b.row(B, 0).rect);
    b.pointer(at);
    b.end(DragEndCause::ButtonUp, at);
    b.end(DragEndCause::MoveSizeEnd, at);
    let floats = b.float_tiles(B, 0);
    let [(3, t)] = floats.as_slice() else { panic!("on that monitor's layer: {floats:?}") };
    let held = ((at.0 - t.x) / t.w, (at.1 - t.y) / t.h);
    assert!(near(held.0 * 100.0, grip.0 * 100.0) && near(held.1 * 100.0, grip.1 * 100.0), "under the hand by its grip: {held:?} vs {grip:?}");
    assert!(b.pins.is_empty(), "no pin while overview is open");
    b.close();
    assert_eq!(b.pins, vec![(3, true)], "once, at close");
}

#[test]
fn a_rule_sticky_float_is_never_asked_to_pin() {
    let mut b = Bench::floats(true);
    b.carry(5);
    b.chord();
    assert_eq!(b.frame_kind(), (true, true), "framed sticky by its own kind");
    b.press(Middle);
    let at = centre(b.row(B, 0).rect);
    b.pointer(at);
    b.end(DragEndCause::ButtonUp, at);
    b.close();
    assert!(b.pins.is_empty(), "{:?}", b.pins);
}

#[test]
fn a_carry_not_yet_lifted_when_the_hot_corner_fires_is_lifted_and_shows_the_thumbnail() {
    let mut b = Bench::new(false);
    b.pressed(3);
    b.corner();
    assert!(b.layout.overview_open());
    assert!(b.thumb(A).is_some(), "in hand");
    assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2]], "lifted out of its column");
    let at = centre(b.row(A, 1).rect);
    b.pointer(at);
    b.end(DragEndCause::ButtonUp, at);
    b.end(DragEndCause::MoveSizeEnd, at);
    assert_eq!(b.window_ids(A, 1), vec![vec![3]]);
    b.close();
    assert_eq!(b.opacity.last(), Some(&(3, DragLevel::Normal)));
}

/// Float 4 pressed, moved 100 px right (the move loop's frame), and handed over by the hot corner.
fn float_handed() -> Bench {
    let mut b = Bench::floats(false);
    b.carry(4);
    b.corner();
    b
}

#[test]
fn a_float_carried_by_its_title_bar_continues_as_a_float_carry_at_its_own_size_times_the_zoom() {
    let mut own = Bench::floats(false);
    own.chord();
    let tile = own.float_tiles(A, 0).into_iter().find(|(id, _)| *id == 4).expect("its tile").1;
    let mut b = float_handed();
    let (w, h, _, floating) = b.thumb(A).expect("in hand");
    assert!(floating && near(w, tile.w) && near(h, tile.h), "{w}x{h} vs {tile:?}");
    assert!(b.opacity.contains(&(4, DragLevel::Hidden)), "the real window is hidden: {:?}", b.opacity);
    b.pointer(centre(b.row(A, 0).columns[0].rect));
    assert!(b.hint().is_none(), "no insert hint while aimed at the layer");
    assert!(b.float_tiles(A, 0).iter().all(|(id, _)| *id != 4), "off its layer while in hand");
}

#[test]
fn a_handed_float_dropped_on_another_row_lands_there_under_the_hand() {
    let mut b = float_handed();
    let (_, _, grip, _) = b.thumb(A).expect("in hand");
    let at = centre(b.row(A, 1).rect);
    b.pointer(at);
    b.end(DragEndCause::ButtonUp, at);
    b.end(DragEndCause::MoveSizeEnd, at);
    let floats = b.float_tiles(A, 1);
    let [(4, t)] = floats.as_slice() else { panic!("{floats:?}") };
    let held = ((at.0 - t.x) / t.w, (at.1 - t.y) / t.h);
    assert!(near(held.0 * 100.0, grip.0 * 100.0) && near(held.1 * 100.0, grip.1 * 100.0), "{held:?} vs {grip:?}");
    assert!(b.float_tiles(A, 0).iter().all(|(id, _)| *id != 4));
}

#[test]
fn esc_and_a_miss_put_a_handed_float_back_on_its_layer_at_its_rectangle() {
    let mut own = Bench::floats(false);
    own.chord();
    let home = own.float_tiles(A, 0).into_iter().find(|(id, _)| *id == 4).expect("its tile").1;
    for miss in [false, true] {
        let mut b = float_handed();
        b.pointer((600.0, 450.0));
        if miss {
            let at = (-30.0, 450.0);
            b.pointer(at);
            b.end(DragEndCause::ButtonUp, at);
        } else {
            esc(&mut b);
        }
        let tile = b.float_tiles(A, 0).into_iter().find(|(id, _)| *id == 4).expect("back on its layer").1;
        assert!(near(tile.x, home.x) && near(tile.y, home.y) && near(tile.w, home.w) && near(tile.h, home.h), "{tile:?} vs {home:?}");
    }
}


// ---- Ticket 04: a column dragged by its tab strip continues in overview ----

fn strip_ev(b: &mut Bench, phase: PointerPhase, at: (f64, f64)) -> Vec<PlacementIntent> {
    let at_ms = b.tick();
    b.feed(DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::TabStrip, phase, at }, at_ms })
}

/// The hand on the tab strip's overlay, as the shell reports it: the cursor and the overlay's move.
fn strip_to(b: &mut Bench, at: (f64, f64)) {
    b.pointer(at);
    strip_ev(b, PointerPhase::Moved, at);
}

/// Column 3 (focused) pressed on the strip band above it and dragged past the threshold.
fn strip_press(b: &mut Bench) {
    let at_ms = b.tick();
    b.feed(DomainEvent::FocusObserved { id: WindowId(3), monitor: A, has_owner: false, at_ms });
    let r = b.rect(3);
    let press = (r.x + r.w / 2.0, r.y - 10.0);
    b.pointer(press);
    strip_ev(b, PointerPhase::Down, press);
    strip_to(b, (press.0 - 60.0, press.1 + 30.0));
}

fn strip_drag() -> Bench {
    let mut b = Bench::new(false);
    strip_press(&mut b);
    b
}

/// What overview itself shows for column 3 taken by its plate.
fn own_column_thumb() -> (f64, f64) {
    let mut b = Bench::new(false);
    b.chord();
    let plate = b.row(A, 0).columns[2].plate;
    let (x, y) = centre(plate);
    let at_ms = b.tick();
    let ev = |phase, at| DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::Overview, phase, at }, at_ms };
    b.feed(ev(PointerPhase::Down, (x, y)));
    b.feed(ev(PointerPhase::Moved, (x + 17.0, y + 1.0)));
    let (w, h, ..) = b.thumb(A).expect("overview's own column thumbnail");
    (w, h)
}

#[test]
fn the_hot_corner_hands_a_strip_dragged_column_to_overview_as_its_own_thumbnail() {
    let mut b = strip_drag();
    b.corner();
    assert!(b.layout.overview_open());
    let (w, h, grip, floating) = b.thumb(A).expect("the column is in hand in overview");
    let (ow, oh) = own_column_thumb();
    assert!(near(w, ow) && near(h, oh), "{w}x{h} vs overview's own {ow}x{oh}");
    assert!(!floating && grip.0 > 0.3 && grip.0 < 0.7, "{grip:?}");
    assert!(grip.1 < 0.0, "the press was on the strip above the column: {grip:?}");
}

#[test]
fn a_handed_column_aims_seams_only_and_ignores_the_right_and_middle_buttons() {
    let mut b = strip_drag();
    b.chord();
    let col = b.row(A, 0).columns[0].rect;
    strip_to(&mut b, (col.x + col.w / 2.0, centre(col).1));
    assert!(b.thumb(A).is_some(), "the column is in hand");
    let (_, join) = b.hint().expect("a seam");
    assert!(!join, "a column never joins");
    let on_1 = centre(b.row(A, 1).rect);
    strip_to(&mut b, on_1);
    let (_, join) = b.hint().expect("a seam on the other row");
    assert!(!join);
    let before = (b.hint(), b.thumb(A));
    for button in [MouseButton::Right, MouseButton::Middle] {
        for down in [true, false] {
            let at_ms = b.tick();
            b.feed(DomainEvent::Pointer { input: PointerInput::Button { button, down }, at_ms });
        }
    }
    assert_eq!((b.hint(), b.thumb(A)), before);
}

#[test]
fn a_strip_release_over_another_workspaces_row_lands_the_column_there_and_overview_stays() {
    let mut b = strip_drag();
    b.chord();
    let at = centre(b.row(A, 1).rect);
    strip_to(&mut b, at);
    strip_ev(&mut b, PointerPhase::Up, at);
    assert!(b.layout.overview_open());
    assert_eq!(b.window_ids(A, 1), vec![vec![3]]);
    assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2]]);
    assert_eq!(b.layout.overview_rows().iter().find(|r| r.selected).map(|r| r.workspace), Some(0));
    b.close();
    b.chord();
    assert_eq!(b.window_ids(A, 1), vec![vec![3]], "still there after the close");
}

#[test]
fn a_strip_release_over_another_monitors_row_lands_on_that_monitor() {
    let mut b = Bench::new(true);
    strip_press(&mut b);
    b.chord();
    let at = centre(b.row(B, 0).rect);
    strip_to(&mut b, at);
    assert!(b.thumb(B).is_some(), "the thumbnail follows the hand to the other monitor");
    strip_ev(&mut b, PointerPhase::Up, at);
    assert!(b.layout.overview_open());
    assert_eq!(b.window_ids(B, 0), vec![vec![3]]);
    assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2]]);
}

#[test]
fn esc_and_a_release_over_nowhere_put_a_handed_column_back_at_its_own_seam() {
    let mut b = strip_drag();
    b.chord();
    let on_1 = centre(b.row(A, 1).rect);
    strip_to(&mut b, on_1);
    esc(&mut b);
    assert!(b.layout.overview_open());
    assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2], vec![3]]);
    assert_eq!(b.window_ids(A, 1), Vec::<Vec<u64>>::new());
    strip_ev(&mut b, PointerPhase::Up, (10.0, 10.0));
    assert!(b.layout.overview_open(), "the spent press's release closes nothing");
    assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2], vec![3]]);

    let mut b = strip_drag();
    b.chord();
    let on_1 = centre(b.row(A, 1).rect);
    strip_to(&mut b, on_1);
    strip_to(&mut b, (-30.0, 450.0));
    strip_ev(&mut b, PointerPhase::Up, (-30.0, 450.0));
    assert!(b.layout.overview_open());
    assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2], vec![3]]);
    assert_eq!(b.window_ids(A, 1), Vec::<Vec<u64>>::new());
}

#[test]
fn closing_with_the_button_down_gives_the_column_back_and_the_strip_release_drops_as_before() {
    let run = |round_trip: bool| {
        let mut b = strip_drag();
        if round_trip {
            b.chord();
            assert!(b.thumb(A).is_some());
            b.chord();
            assert!(b.thumb(A).is_none(), "the strip drag shows no thumbnail");
        }
        strip_to(&mut b, (10.0, 400.0));
        strip_ev(&mut b, PointerPhase::Up, (10.0, 400.0));
        let mut ids: Vec<(u64, i64)> = (1..=3).map(|i| (i, b.rect(i).x.round() as i64)).collect();
        ids.sort_by_key(|(_, x)| *x);
        ids.into_iter().map(|(i, _)| i).collect::<Vec<_>>()
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn a_release_the_overview_surface_reports_while_a_column_is_handed_is_the_columns_drop() {
    // Hiding the strip window can end its capture: the button-up then arrives as overview's own.
    let mut b = strip_drag();
    b.chord();
    let at = centre(b.row(A, 1).rect);
    strip_to(&mut b, at);
    let at_ms = b.tick();
    b.feed(DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::Overview, phase: PointerPhase::Up, at }, at_ms });
    assert!(b.layout.overview_open(), "a drop is not a click on a tile");
    assert_eq!(b.window_ids(A, 1), vec![vec![3]]);
    assert_eq!(b.window_ids(A, 0), vec![vec![1], vec![2]]);
}

#[test]
fn the_arrows_walk_the_workspaces_while_a_handed_window_is_in_hand() {
    let mut b = Bench::new(false);
    b.carry(3);
    b.corner();
    let at_ms = b.tick();
    b.feed(DomainEvent::Key { chord: niriwin::model::input::chord(0, niriwin::model::input::VK_DOWN), at_ms });
    esc(&mut b);
    assert!(b.layout.overview_open());
    assert_eq!(b.layout.overview_rows().iter().find(|r| r.selected).map(|r| r.workspace), Some(1), "Down moved to the next workspace");
}
