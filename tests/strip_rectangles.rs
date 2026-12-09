//! Characterisation of the strip's rectangles: what `MoveAndSize` the live relayout
//! emits today, pinned through the layout seam (events in, placement intents out).
//!
//! These tests describe the program as it is, not as it should be. Stage 1 of the
//! one-scene effort routes the relayout through one projection; a rectangle that moves
//! by a pixel must fail here. Every assertion is a rectangle in screen coordinates, and
//! a parked window is asserted as a parked position.
//!
//! One monitor is 1200x940 with a 900 px work area, so at gap 0 and margin 0 a third is
//! a round 400 and the arithmetic can be checked without a calculator. No Win32, no
//! sleeping, no private field.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc, PointerInput};
use niriwin::model::geom::Rect;
use niriwin::model::height::AssignedHeight;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
/// No gap, no margin, no tab band: the strip is its columns and nothing else.
const BARE: &str = "[layout]\ngap = 0\nmargin = 0\n[appearance]\ntab-strip = 0\n";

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
    /// Monitors in a row, each 1200 wide and touching, with the given scales.
    fn row(config: &str, monitors: &[(MonitorId, f64)]) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            clock: 1_000,
        };
        b.layout.configure(&Config::parse(config), &[]);
        let descs = monitors
            .iter()
            .enumerate()
            .map(|(i, (id, scale))| {
                let x = 1200.0 * i as f64;
                MonitorDesc {
                    id: *id,
                    bounds: Rect::new(x, 0.0, 1200.0, 940.0),
                    work_area: Rect::new(x, 0.0, 1200.0, 900.0),
                    scale: *scale,
                    primary: i == 0,
                    key: None,
                }
            })
            .collect();
        b.feed(DomainEvent::Topology {
            monitors: descs,
            desktop: Rect::new(0.0, 0.0, 1200.0 * monitors.len() as f64, 940.0),
            at_ms: 0,
        });
        b
    }

    fn with(config: &str) -> Bench {
        Bench::row(config, &[(MON, 1.0)])
    }

    fn feed(&mut self, event: DomainEvent) {
        for i in self.layout.handle(&event) {
            if let PlacementIntent::Batch(b) = i {
                for e in b.entries() {
                    self.placed.insert(e.id, e.target);
                }
            }
        }
    }

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// A window born at `x` on `monitor`, which then arrives where it was asked to.
    fn born_on(&mut self, id: u64, x: f64, monitor: MonitorId) {
        let at_ms = self.tick();
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(x, 100.0, 300.0, 300.0),
            minimized: false,
            monitor,
            at_ms,
        });
        self.lands(id);
    }

    fn born(&mut self, id: u64, x: f64) {
        self.born_on(id, x, MON);
    }

    fn lands(&mut self, id: u64) {
        let at_ms = self.tick();
        let id = WindowId(id);
        if let Some(Target::MoveAndSize(frame)) = self.placed.get(&id).copied() {
            self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
        }
    }

    fn focus(&mut self, id: u64, monitor: MonitorId) {
        let at_ms = self.tick();
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor,
            has_owner: false,
            at_ms,
        });
    }

    fn press(&mut self, action: Action) {
        let at_ms = self.tick();
        let chord = (0..16u32)
            .flat_map(|modifiers| (0..=0xFFu32).map(move |vk| Chord { vk, modifiers }))
            .find(|c| self.layout.bindings().action(*c) == Some(action))
            .expect("the verb is in the default table");
        self.feed(DomainEvent::Key { chord, at_ms });
    }

    fn wheel(&mut self, delta: i32) {
        let at_ms = self.tick();
        self.feed(DomainEvent::Pointer {
            input: PointerInput::Wheel { shift: false, horizontal: true, delta },
            at_ms,
        });
    }

    /// A continuous scroll of the strip by `px`, under a cursor that is on the monitor.
    fn scroll(&mut self, px: i32) {
        let at_ms = self.tick();
        self.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 600.0, y: 400.0 }, at_ms });
        let mut left = px;
        while left > 0 {
            self.wheel(left.min(50));
            left -= 50;
        }
    }

    fn share(&mut self, id: u64, share: f64) {
        let at_ms = self.tick();
        for i in self.layout.set_window_height(WindowId(id), AssignedHeight::Share(share), at_ms) {
            if let PlacementIntent::Batch(b) = i {
                for e in b.entries() {
                    self.placed.insert(e.id, e.target);
                }
            }
        }
    }

    /// `second` is pulled into `first`'s column; `first` stays the focused window.
    fn stack(&mut self, first: u64, second: u64, x: f64) {
        self.born(second, x);
        self.focus(first, MON);
        // The right-hand neighbour joins this column, focused: one step right, then sent left.
        self.press(Action::FocusColumnRight);
        self.press(Action::ConsumeOrExpelWindowLeft);
        self.press(Action::FocusWindowUp);
    }

    /// What each window was last asked for: a rectangle, or `None` for a parked window.
    fn at(&self, ids: &[u64]) -> Vec<Option<Rect>> {
        ids.iter()
            .map(|id| match self.placed.get(&WindowId(*id)) {
                Some(Target::MoveAndSize(r)) => Some(*r),
                _ => None,
            })
            .collect()
    }

    fn parked_at(&self, id: u64) -> (f64, f64) {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveOnly { x, y }) => (*x, *y),
            other => panic!("window {id} is not parked: {other:?}"),
        }
    }
}

/// A third of the 1184 px layout area less two gaps of 8 is not whole: 1168 / 3.
const W3: f64 = 1168.0 / 3.0;

fn r(x: f64, y: f64, w: f64, h: f64) -> Option<Rect> {
    Some(Rect::new(x, y, w, h))
}

#[test]
fn plain_columns_tile_the_work_area_in_thirds_in_birth_order() {
    let mut b = Bench::with(BARE);
    for (id, x) in [(1, 0.0), (2, 500.0), (3, 1000.0)] {
        b.born(id, x);
    }
    assert_eq!(
        b.at(&[1, 2, 3]),
        vec![r(0.0, 0.0, 400.0, 900.0), r(400.0, 0.0, 400.0, 900.0), r(800.0, 0.0, 400.0, 900.0)]
    );
}

#[test]
fn a_widened_column_pushes_its_right_neighbours_along_by_its_actual_width() {
    let mut b = Bench::with(BARE);
    for (id, x) in [(1, 0.0), (2, 500.0), (3, 1000.0)] {
        b.born(id, x);
    }
    b.focus(1, MON);
    b.press(Action::WidthWider);
    assert_eq!(
        b.at(&[1, 2, 3]),
        vec![r(0.0, 0.0, 600.0, 900.0), r(600.0, 0.0, 400.0, 900.0), r(1000.0, 0.0, 400.0, 900.0)]
    );
}

#[test]
fn a_column_at_full_width_fills_the_work_area() {
    let mut b = Bench::with(BARE);
    for (id, x) in [(1, 0.0), (2, 500.0)] {
        b.born(id, x);
    }
    b.focus(1, MON);
    for _ in 0..3 {
        b.press(Action::WidthWider);
    }
    assert_eq!(b.at(&[1, 2]), vec![r(0.0, 0.0, 1200.0, 900.0), None]);
    assert_eq!(b.parked_at(2), (1208.0, 0.0));
}

#[test]
fn the_default_gap_and_margin_inset_the_strip_and_space_the_columns() {
    let mut b = Bench::with("");
    for (id, x) in [(1, 0.0), (2, 500.0), (3, 1000.0)] {
        b.born(id, x);
    }
    assert_eq!(
        b.at(&[1, 2, 3]),
        vec![r(8.0, 8.0, W3, 884.0), r(8.0 + W3 + 8.0, 8.0, W3, 884.0), r(8.0 + 2.0 * (W3 + 8.0), 8.0, W3, 884.0)]
    );
}

#[test]
fn a_column_scrolled_partly_off_screen_keeps_its_size_and_hangs_over_the_left_edge() {
    let mut b = Bench::with(BARE);
    for (id, x) in [(1, 0.0), (2, 500.0), (3, 1000.0)] {
        b.born(id, x);
    }
    b.scroll(100);
    assert_eq!(
        b.at(&[1, 2, 3]),
        vec![r(-100.0, 0.0, 400.0, 900.0), r(300.0, 0.0, 400.0, 900.0), r(700.0, 0.0, 400.0, 900.0)]
    );
}

#[test]
fn a_column_scrolled_wholly_off_screen_is_parked_and_never_given_a_size() {
    let mut b = Bench::with(BARE);
    for (id, x) in [(1, 0.0), (2, 500.0), (3, 1000.0)] {
        b.born(id, x);
    }
    b.scroll(400);
    assert_eq!(b.at(&[1]), vec![None]);
    assert_eq!(b.parked_at(1), (1208.0, 0.0));
    assert_eq!(b.at(&[2, 3]), vec![r(0.0, 0.0, 400.0, 900.0), r(400.0, 0.0, 400.0, 900.0)]);
}

#[test]
fn a_lone_column_fills_the_strip_when_the_full_width_rule_is_on() {
    let mut b = Bench::with(&format!("{BARE}[window]\nfull-width-when-alone = true\n"));
    b.born(1, 0.0);
    assert_eq!(b.at(&[1]), vec![r(0.0, 0.0, 1200.0, 900.0)]);
    // A second column ends the rule: both go back to their own widths.
    b.born(2, 500.0);
    assert_eq!(b.at(&[1, 2]), vec![r(0.0, 0.0, 400.0, 900.0), r(400.0, 0.0, 400.0, 900.0)]);
}

#[test]
fn a_lone_column_keeps_a_third_when_the_full_width_rule_is_off() {
    let mut b = Bench::with(BARE);
    b.born(1, 0.0);
    assert_eq!(b.at(&[1]), vec![r(0.0, 0.0, 400.0, 900.0)]);
}

#[test]
fn a_tabbed_column_of_one_tab_is_a_plain_column() {
    let mut b = Bench::with("[layout]\ngap = 0\nmargin = 0\n[appearance]\ntab-strip = 24\n");
    b.born(1, 0.0);
    b.press(Action::ToggleTabbed);
    assert_eq!(b.at(&[1]), vec![r(0.0, 0.0, 400.0, 900.0)]);
}

#[test]
fn a_tabbed_column_of_several_tabs_shows_the_visible_one_under_the_tab_band() {
    let mut b = Bench::with("[layout]\ngap = 0\nmargin = 0\n[appearance]\ntab-strip = 24\n");
    b.born(1, 0.0);
    b.stack(1, 2, 500.0);
    b.press(Action::ToggleTabbed);
    // The visible tab takes the column below the band; the other tab is parked.
    assert_eq!(b.at(&[1]), vec![r(0.0, 24.0, 400.0, 876.0)]);
    assert_eq!(b.at(&[2]), vec![None]);
    assert_eq!(b.parked_at(2), (1208.0, 24.0));
}

#[test]
fn stacked_windows_split_the_column_equally_when_none_has_a_height() {
    let mut b = Bench::with(BARE);
    b.born(1, 0.0);
    b.stack(1, 2, 500.0);
    assert_eq!(b.at(&[1, 2]), vec![r(0.0, 0.0, 400.0, 450.0), r(0.0, 450.0, 400.0, 450.0)]);
}

#[test]
fn a_fixed_height_takes_its_share_and_the_auto_window_takes_the_rest() {
    let mut b = Bench::with(BARE);
    b.born(1, 0.0);
    b.stack(1, 2, 500.0);
    b.share(1, 0.25);
    assert_eq!(b.at(&[1, 2]), vec![r(0.0, 0.0, 400.0, 225.0), r(0.0, 225.0, 400.0, 675.0)]);
}

#[test]
fn a_column_taller_than_the_area_scrolls_vertically_to_its_focused_window() {
    let mut b = Bench::with(BARE);
    b.born(1, 0.0);
    b.stack(1, 2, 500.0);
    b.share(1, 0.8);
    b.share(2, 0.8);
    // Focus is on the first window: the column starts at the top and overflows below.
    assert_eq!(b.at(&[1, 2]), vec![r(0.0, 0.0, 400.0, 720.0), r(0.0, 720.0, 400.0, 720.0)]);
    b.press(Action::FocusWindowDown);
    // Focus on the second: the column is carried up so that window is in view.
    assert_eq!(b.at(&[1, 2]), vec![r(0.0, -540.0, 400.0, 720.0), r(0.0, 180.0, 400.0, 720.0)]);
}

#[test]
fn a_minimized_window_keeps_its_last_rectangle_and_its_neighbour_fills_the_column() {
    let mut b = Bench::with(BARE);
    b.born(1, 0.0);
    b.stack(1, 2, 500.0);
    b.born(3, 1000.0);
    let at_ms = b.tick();
    b.feed(DomainEvent::MinimizedChanged { id: WindowId(2), minimized: true, at_ms });
    assert_eq!(
        b.at(&[1, 2, 3]),
        vec![r(0.0, 0.0, 400.0, 900.0), r(0.0, 450.0, 400.0, 450.0), r(400.0, 0.0, 400.0, 900.0)]
    );
}

#[test]
fn a_hidden_workspaces_columns_are_all_parked() {
    let mut b = Bench::with(BARE);
    for (id, x) in [(1, 0.0), (2, 500.0)] {
        b.born(id, x);
    }
    b.press(Action::WorkspaceDown);
    assert_eq!(b.at(&[1, 2]), vec![None, None]);
    assert_eq!((b.parked_at(1), b.parked_at(2)), ((1208.0, 0.0), (1208.0, 0.0)));
}

#[test]
fn two_monitors_each_lay_out_their_own_strip_from_their_own_origin() {
    let mut b = Bench::row(BARE, &[(MON, 1.0), (MON2, 1.0)]);
    b.born_on(1, 0.0, MON);
    b.born_on(2, 500.0, MON);
    b.born_on(3, 1300.0, MON2);
    b.born_on(4, 1800.0, MON2);
    assert_eq!(
        b.at(&[1, 2, 3, 4]),
        vec![
            r(0.0, 0.0, 400.0, 900.0),
            r(400.0, 0.0, 400.0, 900.0),
            r(1200.0, 0.0, 400.0, 900.0),
            r(1600.0, 0.0, 400.0, 900.0)
        ]
    );
}

#[test]
fn a_column_over_a_seam_to_a_monitor_of_another_scale_is_clipped_at_the_seam() {
    let mut b = Bench::row(BARE, &[(MON, 1.0), (MON2, 2.0)]);
    for (id, x) in [(1, 0.0), (2, 500.0), (3, 1000.0), (4, 1500.0)] {
        b.born_on(id, x, MON);
    }
    b.scroll(100);
    assert_eq!(
        b.at(&[1, 2, 3, 4]),
        vec![r(-100.0, 0.0, 400.0, 900.0), r(300.0, 0.0, 400.0, 900.0), r(700.0, 0.0, 400.0, 900.0), r(1100.0, 0.0, 100.0, 900.0)]
    );
}




#[test]
fn a_workspace_comes_back_at_its_own_scroll_after_another_was_shown() {
    let mut b = Bench::with(BARE);
    for (id, x) in [(1, 0.0), (2, 500.0), (3, 1000.0)] {
        b.born(id, x);
    }
    b.scroll(100);
    b.press(Action::WorkspaceDown);
    b.press(Action::WorkspaceUp);
    assert_eq!(
        b.at(&[1, 2, 3]),
        vec![r(-100.0, 0.0, 400.0, 900.0), r(300.0, 0.0, 400.0, 900.0), r(700.0, 0.0, 400.0, 900.0)]
    );
}

#[test]
fn the_projection_at_zoom_one_under_a_camera_the_caller_moves_lays_the_strip_out_at_that_scroll() {
    use niriwin::model::overview::Camera;
    let mut b = Bench::with(BARE);
    for (id, x) in [(1, 0.0), (2, 500.0), (3, 1000.0)] {
        b.born(id, x);
    }
    let camera = Camera { zoom: 1.0, shown: 0, shift: 0.0, offsets: vec![250.0; 10], pan: None, selected: None };
    let rows = b.layout.project(MON, &camera);
    let xs: Vec<f64> = rows[0].columns.iter().map(|c| c.tiles[0].rect.x).collect();
    assert_eq!(xs, vec![-250.0, 150.0, 550.0]);
    assert_eq!(rows[0].columns[0].tiles[0].rect, Rect::new(-250.0, 0.0, 400.0, 900.0));
}
