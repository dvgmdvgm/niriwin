//! Gaps and margins: **the layout area**, at the model seam.
//!
//! The desktop stops being edge to edge. Two numbers arrive from `[layout]` - a gap
//! between columns and a margin around the strip - and the whole of the margin's
//! mechanism is one inset of one rectangle. That is what this file is here to hold:
//! that no consumer of geometry ever grew a margin term of its own, and that the five
//! consequences the spec names fall out of that single inset rather than out of five
//! rules.
//!
//! * **the inset** - a pure function, tested directly;
//! * **the ceiling** - a quarter of the dimension, per monitor, at the moment of use;
//! * **the derived quantities** - width fractions, height shares and the overview
//!   rows, all taken of the layout area;
//! * **the bleed-through** - a margin is not a wall, and a column wholly inside one
//!   parks without a sliver;
//! * **the curtain** - aimed past the layout area's edge and never clipped at it.
//!
//! No Win32, no sleeping, no private field: domain events in, placement intents out.

use std::collections::BTreeMap;

use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::actions::Action;
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc, PointerInput};
use niriwin::model::geom::Rect;
use niriwin::model::height::AssignedHeight;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{OverlayHint, Participant, PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
/// A second monitor, deliberately a quarter the size of the first: one config file,
/// two ceilings.
const MON2: MonitorId = MonitorId(2);

const DESKTOP: Rect = Rect::new(0.0, 0.0, 2400.0, 940.0);
const BOUNDS: Rect = Rect::new(0.0, 0.0, 1208.0, 940.0);
/// 1208 rather than a round number so that a third of the layout area is whole at the
/// default gap: `(1192 + 8) / 3 - 8 == 392`. The arithmetic is the point of the file,
/// and a reader should be able to check it without a calculator.
const WORK: Rect = Rect::new(0.0, 0.0, 1208.0, 900.0);
const BOUNDS2: Rect = Rect::new(2000.0, 0.0, 400.0, 400.0);
const WORK2: Rect = Rect::new(2000.0, 0.0, 400.0, 400.0);

/// The default air: [`Config::default`] says 8 and 8, and the shell configures the
/// model whether or not a file exists.
///
/// All four edges are the inset and nothing else. The tab strip is **not** in here:
/// its band comes out of the tabbed column's own rectangle, so a desktop with nothing
/// tabbed on it pays the strip not one pixel.
const AREA: Rect = Rect::new(8.0, 8.0, 1192.0, 884.0);
const GAP: f64 = 8.0;
const THIRD: f64 = 392.0;

/// The horizontal wheel is a discrete verb at or above half a notch, so a continuous
/// scroll has to be spelled in steps below it.
const STEP: i32 = 50;
/// Where the two monitors of [`Bench::seamed`] touch.
const SEAM_X: f64 = 1200.0;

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

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    /// What each monitor's overlay was last told. The margin's own cases read placement
    /// only, but the tab strip's band is spent on both sides of the seam - the column
    /// gives it up and the strip is drawn in it - so the half that is a hint has to be
    /// readable here too.
    overlays: BTreeMap<MonitorId, Vec<OverlayHint>>,
    clock: u64,
}

impl Bench {
    fn with(text: &str) -> Bench {
        Bench::at_scales(text, 1.0, 1.0)
    }

    /// The same two monitors at two scales. One configured distance is one *logical*
    /// distance, so what the intents carry differs by exactly the scale of the monitor
    /// the strip was laid out on.
    fn at_scales(text: &str, scale: f64, scale2: f64) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            overlays: BTreeMap::new(),
            clock: 1_000,
        };
        b.layout.configure(&Config::parse(text), &[]);
        b.feed(DomainEvent::Topology {
            monitors: vec![
                MonitorDesc {
                    id: MON,
                    bounds: BOUNDS,
                    work_area: WORK,
                    scale,
                    primary: true,
                    key: None,
                },
                MonitorDesc {
                    id: MON2,
                    bounds: BOUNDS2,
                    work_area: WORK2,
                    scale: scale2,
                    primary: false,
                    key: None,
                },
            ],
            desktop: DESKTOP,
            at_ms: 0,
        });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        self.record(out)
    }

    /// The desktop as the intents describe it: what each window was last asked for.
    fn record(&mut self, out: Vec<PlacementIntent>) -> Vec<PlacementIntent> {
        for i in &out {
            match i {
                PlacementIntent::Batch(b) => {
                    for e in b.entries() {
                        self.placed.insert(e.id, e.target);
                    }
                }
                PlacementIntent::Overlay { monitor, hints } => {
                    self.overlays.insert(*monitor, hints.clone());
                }
                _ => {}
            }
        }
        out
    }

    /// The tab strip as the shell was told about it - one per program, because there is
    /// one focus, so a second one anywhere is the failure and not a caller's detail.
    fn striped(&self) -> Option<Rect> {
        let mut found: Vec<Rect> = self
            .overlays
            .values()
            .flatten()
            .filter_map(|h| match h {
                OverlayHint::TabStrip { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect();
        assert!(found.len() < 2, "more than one tab strip: {found:?}");
        found.pop()
    }

    /// Two monitors side by side, touching at [`SEAM_X`], same scale.
    fn seamed() -> Bench {
        Bench::row(&[(MON, 1.0), (MON2, 1.0)])
    }

    /// Monitors in a row, each 1200 wide, touching, with the given scales.
    fn row(monitors: &[(MonitorId, f64)]) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            overlays: BTreeMap::new(),
            clock: 1_000,
        };
        b.layout.configure(&Config::parse(""), &[]);
        let descs: Vec<MonitorDesc> = monitors
            .iter()
            .enumerate()
            .map(|(i, (id, scale))| {
                let x = SEAM_X * i as f64;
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
            desktop: Rect::new(0.0, 0.0, SEAM_X * monitors.len() as f64, 940.0),
            at_ms: 0,
        });
        b
    }

    /// The seam cuts the shell was last told for one monitor: id, whole, visible.
    fn cuts(&self, monitor: MonitorId) -> Vec<(WindowId, Rect, Rect)> {
        self.overlays
            .get(&monitor)
            .into_iter()
            .flatten()
            .filter_map(|h| match h {
                OverlayHint::SeamCut { id, whole, visible, .. } => Some((*id, *whole, *visible)),
                _ => None,
            })
            .collect()
    }

    fn born_on(&mut self, id: u64, x: f64, monitor: MonitorId) {
        self.clock += 1;
        let at_ms = self.clock;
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

    /// The window arrives where it was asked to - what the shell reports back. A
    /// settled desktop is what makes the next episode's intents mean something.
    fn lands(&mut self, id: u64) {
        self.clock += 1;
        let at_ms = self.clock;
        let id = WindowId(id);
        let Some(Target::MoveAndSize(frame)) = self.placed.get(&id).copied() else {
            return;
        };
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
    }

    fn point(&mut self, input: PointerInput) -> Vec<PlacementIntent> {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Pointer { input, at_ms })
    }

    /// The `Mod`+RMB vertical gesture's door: a fixed share of the viewport's height.
    /// Which viewport that is - the work area or the layout area - is the whole
    /// question one of the tests below asks.
    fn set_height(&mut self, id: u64, share: f64) {
        self.clock += 1;
        let at_ms = self.clock;
        let out = self
            .layout
            .set_window_height(WindowId(id), AssignedHeight::Share(share), at_ms);
        self.record(out);
    }

    /// The cursor picks the monitor a scroll is about, so it has to be somewhere.
    fn at(&mut self, x: f64, y: f64) {
        self.point(PointerInput::Moved { x, y });
    }

    /// A continuous scroll of the strip by `px` logical pixels, at the default
    /// calibration of one pixel per wheel unit.
    fn scroll(&mut self, px: i32) -> Vec<PlacementIntent> {
        let mut out = Vec::new();
        let mut left = px;
        while left > 0 {
            let delta = left.min(STEP);
            out = self.point(PointerInput::Wheel { shift: false,
                horizontal: true,
                delta,
            });
            left -= delta;
        }
        out
    }

    /// A verb through the one door the model has - a chord off its own binding table.
    /// There is no other way in: the display-mode toggle has exactly one caller and it
    /// is the user's key, and the membership verbs are no different.
    fn press(&mut self, action: Action) {
        self.clock += 1;
        let at_ms = self.clock;
        let mut found = None;
        'search: for modifiers in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let c = Chord { vk, modifiers };
                if self.layout.bindings().action(c) == Some(action) {
                    found = Some(c);
                    break 'search;
                }
            }
        }
        let chord = found.expect("the verb is in the default table");
        self.feed(DomainEvent::Key { chord, at_ms });
    }

    /// **A stack**: the window born second consumes the one born first, so the column
    /// holds two and the taken window is the visible tab. A strip is a switch, so it is
    /// drawn over a column that has something to switch between and over no other - a
    /// tabbed column of one is a column (`model::tabbed::stacked`), which is why every
    /// measurement of the band below is taken over a pair.
    fn stack_tabbed(&mut self, first: u64, second: u64, x: f64, monitor: MonitorId) {
        self.born_on(second, x, monitor);
        // Which column a verb is addressed to is the *focus's*, and focus is reality's
        // to author - so the bench says which window the user is looking at rather
        // than leaving the verbs below to guess.
        self.focus(first, monitor);
        // The second window joins the first one's column: the user looks at it and sends
        // it left. It lands focused, so the first one is put back on top - the visible
        // tab is the window the caller then measures.
        self.focus(second, monitor);
        self.press(Action::ConsumeOrExpelWindowLeft);
        self.press(Action::FocusWindowUp);
        self.press(Action::ToggleTabbed);
    }

    /// Who the user is looking at. Reality authors the foreground, so this is the only
    /// way a verb below is addressed to one column rather than another.
    fn focus(&mut self, id: u64, monitor: MonitorId) {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor,
            has_owner: false,
            at_ms,
        });
    }

    fn rect(&self, id: u64) -> Option<Rect> {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => Some(*r),
            _ => None,
        }
    }

    fn parked(&self, id: u64) -> bool {
        matches!(
            self.placed.get(&WindowId(id)),
            Some(Target::MoveOnly { .. })
        )
    }
}

fn participants(intents: &[PlacementIntent]) -> Vec<Participant> {
    intents
        .iter()
        .flat_map(|i| match i {
            PlacementIntent::RaiseCurtain { participants, .. } => participants.clone(),
            _ => Vec::new(),
        })
        .collect()
}

// --------------------------------------------------------------------------------
// The inset
// --------------------------------------------------------------------------------

#[test]
fn the_margin_is_one_inset_and_its_ceiling_falls_out_of_the_arithmetic() {
    // The layout area is the work area, inset once. Nothing else about it is stored,
    // computed or remembered.
    assert_eq!(WORK.inset(8.0), Rect::new(8.0, 8.0, 1192.0, 884.0));
    assert_eq!(WORK.inset(0.0), WORK, "no air is not a special case");
    assert_eq!(WORK.inset(-5.0), WORK, "a margin never grows a rectangle");

    // The ceiling is a quarter of *each* dimension separately, so two opposite edges
    // can never eat more than half, and no inset can turn a rectangle inside out.
    let small = Rect::new(0.0, 0.0, 100.0, 40.0);
    assert_eq!(small.inset(1000.0), Rect::new(25.0, 10.0, 50.0, 20.0));
    assert_eq!(small.inset(25.0), small.inset(30.0), "both are at the ceiling");
    assert!(!small.inset(f64::MAX).is_empty());

    // And this is exactly why nothing is stored: the configurator applies live, and
    // re-insetting an already-inset rectangle would answer a different question.
    assert_ne!(WORK.inset(8.0).inset(8.0), WORK.inset(8.0));
}

#[test]
fn the_tab_strips_band_comes_out_of_the_tabbed_column_and_out_of_nothing_else() {
    // The strip stands above the column it belongs to, and the height it needs comes out
    // of **that column** rather than out of the layout area. So all four edges of the
    // area are the margin and nothing but the margin, and a desktop with nothing tabbed
    // on it pays the strip nothing at all.
    let column = |margin: i64, strip: i64, tabbed: bool| {
        let mut b = Bench::with(&format!(
            "[layout]\ngap = 0\nmargin = {margin}\n[appearance]\ntab-strip = {strip}\n"
        ));
        b.born(1, 0.0);
        if tabbed {
            b.stack_tabbed(1, 2, 500.0, MON);
        }
        // Window 1 either way: alone in its column, or the visible tab of the pair,
        // which is given the column's whole height by the mode's own arithmetic.
        let r = b.rect(1).expect("a window on the desktop");
        (r.y - WORK.y, r.h)
    };
    // Untabbed, at every strip height there is: the top edge is the margin's.
    assert_eq!(column(8, 24, false), (8.0, WORK.h - 16.0));
    assert_eq!(column(40, 24, false), (40.0, WORK.h - 80.0));
    assert_eq!(column(0, 24, false), (0.0, WORK.h));
    // Tabbed: one column shorter by one strip, and the margin underneath untouched.
    assert_eq!(column(0, 24, true), (24.0, WORK.h - 24.0));
    assert_eq!(column(8, 24, true), (32.0, WORK.h - 40.0));
    // A strip of nothing draws nothing and therefore costs nothing, in either mode.
    assert_eq!(column(0, 0, true), (0.0, WORK.h));
}

// --------------------------------------------------------------------------------
// The derived quantities
// --------------------------------------------------------------------------------

#[test]
fn width_fractions_are_taken_of_the_layout_area_and_still_tile_it_exactly() {
    let mut b = Bench::with("");
    b.born(1, 0.0);
    b.born(2, 500.0);
    b.born(3, 1000.0);

    // Three columns of "one third", at a gap of 8, tile the layout area edge to edge.
    assert_eq!(b.rect(1), Some(Rect::new(8.0, 8.0, THIRD, 884.0)));
    assert_eq!(b.rect(2), Some(Rect::new(408.0, 8.0, THIRD, 884.0)));
    assert_eq!(b.rect(3), Some(Rect::new(808.0, 8.0, THIRD, 884.0)));

    let (a, c) = (b.rect(1).unwrap(), b.rect(3).unwrap());
    assert!(close(b.rect(2).unwrap().x - a.right(), GAP), "one gap");
    assert!(close(c.x - b.rect(2).unwrap().right(), GAP), "and the other");
    // Air at both ends of the strip, and above and below it, all from the one inset.
    assert!(close(a.x - WORK.x, 8.0));
    assert!(close(WORK.right() - c.right(), 8.0));
    // Above, the air is the margin like every other edge: nothing on this desktop is
    // tabbed, so nothing gave a band back to a tab strip.
    assert!(close(a.y - WORK.y, 8.0));
    assert!(close(WORK.bottom() - a.bottom(), 8.0));
}

#[test]
fn turning_the_air_off_gives_the_edge_to_edge_desktop_back() {
    // The knob's other end, and the reason a nonzero default is a change of air and
    // not of vocabulary: at 0/0 "one third" is a plain third of the work area again.
    let mut b = Bench::with("[layout]\ngap = 0\nmargin = 0\n[appearance]\ntab-strip = 0\n");
    b.born(1, 0.0);
    b.born(2, 500.0);
    b.born(3, 1000.0);

    let a = b.rect(1).unwrap();
    assert_eq!((a.x, a.y, a.h), (0.0, 0.0, WORK.h));
    assert!(close(a.w, WORK.w / 3.0));
    assert!(close(b.rect(3).unwrap().right(), WORK.right()));
}

#[test]
fn height_shares_are_taken_of_the_layout_area_and_overview_rows_of_the_work_area() {
    let mut b = Bench::with("");
    b.born(1, 0.0);
    // A window with no share of its own has the column, and the column has the layout
    // area's height - 884, never the work area's 900.
    let whole = b.rect(1).unwrap();
    assert_eq!(whole, Rect::new(8.0, 8.0, THIRD, 884.0));
    assert!(close(whole.y, AREA.y) && close(whole.bottom(), AREA.bottom()));

    // A share is a fraction, and this is the fraction of what: half of the layout
    // area is 442, half of the work area would have been 450.
    b.set_height(1, 0.5);
    assert!(close(b.rect(1).unwrap().h, 442.0), "{:?}", b.rect(1));

    // Overview's canvas is the work area (every edge that is on is an appbar), with the
    // same margin.
    const OV: Rect = AREA;
    let rows: Vec<_> = b
        .layout
        .overview_rows()
        .into_iter()
        .filter(|r| r.monitor == MON)
        .collect();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|r| close(r.rect.x, OV.x) && close(r.rect.w, OV.w)));
    // The shown workspace is that canvas at the canvas zoom, about its own centre - and
    // no row reaches past it.
    let v = rows[0].view;
    assert!(close(v.w / v.h, OV.w / OV.h));
    assert!(close(v.x + v.w / 2.0, OV.x + OV.w / 2.0));
    assert!(close(v.y + v.h / 2.0, OV.y + OV.h / 2.0));
    assert!(rows.iter().all(|r| r.rect.y >= OV.y && r.rect.bottom() <= OV.bottom()));
}

// --------------------------------------------------------------------------------
// The ceiling, per monitor
// --------------------------------------------------------------------------------

#[test]
fn each_value_is_ceilinged_at_a_quarter_of_the_monitor_it_is_used_on() {
    // One global file, two monitors, two different answers - which is why the ceiling
    // cannot live in the parser: the file is one and the monitors are many.
    let mut b = Bench::with("[layout]\ngap = 4000\nmargin = 4000\n");
    b.born_on(1, 0.0, MON);
    b.born_on(2, 2000.0, MON2);

    // 1208 x 900: a quarter of each dimension, so half of each is left to live on.
    let big = b.rect(1).unwrap();
    assert!(close(big.x, 302.0) && close(big.y, 225.0));
    assert!(close(big.h, 450.0), "half the height, and no less");
    // The gap is ceilinged across the layout area it divides, which is what leaves a
    // third of the strip a sixth of it to be: `f * (W + g) - g` at `g == W / 4`.
    assert!(close(big.w, 604.0 / 6.0), "{} is not W/6", big.w);
    assert!(!big.is_empty(), "the ceiling leaves the layout alive");

    // 400 x 400, under the very same two lines of config.
    let small = b.rect(2).unwrap();
    assert!(close(small.x, 2100.0) && close(small.y, 100.0));
    assert!(close(small.h, 200.0));
    assert!(close(small.w, 200.0 / 6.0));
}

// --------------------------------------------------------------------------------
// The scale, per monitor
// --------------------------------------------------------------------------------

#[test]
fn one_configured_distance_is_one_logical_distance_on_every_scale() {
    // A scale is the second thing, after size, that makes one global number mean two
    // device distances - and the reason `[layout]` spells air as whole pixels and not
    // as a fraction. Eight logical pixels is eight device pixels at 100 % and twelve at
    // 150 %, which is the same amount of air on the glass.
    let mut b = Bench::at_scales("", 1.0, 1.5);
    b.born_on(1, 0.0, MON);
    b.born_on(2, 500.0, MON);
    b.born_on(3, 2000.0, MON2);
    b.born_on(4, 2200.0, MON2);

    // The margin, on all four edges, at the scale of the monitor being laid out.
    let (a, c) = (b.rect(1).unwrap(), b.rect(3).unwrap());
    assert!(close(a.x - WORK.x, 8.0) && close(a.y - WORK.y, 8.0), "{a:?}");
    assert!(close(WORK.bottom() - a.bottom(), 8.0));
    assert!(close(c.x - WORK2.x, 12.0) && close(c.y - WORK2.y, 12.0), "{c:?}");
    assert!(close(WORK2.bottom() - c.bottom(), 12.0));

    // The gap, from the very same line of the file.
    assert!(close(b.rect(2).unwrap().x - a.right(), 8.0));
    assert!(close(b.rect(4).unwrap().x - c.right(), 12.0));

    // And at 100 % nothing moved at all: the first monitor is what it was before this
    // conversion existed, which is what makes the change a change of scale only.
    let mut flat = Bench::with("");
    flat.born_on(1, 0.0, MON);
    flat.born_on(2, 500.0, MON);
    assert_eq!(b.rect(1), flat.rect(1));
    assert_eq!(b.rect(2), flat.rect(2));
}

#[test]
fn the_tab_strips_band_is_scaled_with_the_monitor_it_stands_on() {
    // The band the column gives up and the rectangle the strip is drawn in are one
    // number; scaling one and not the other would put the strip through the window.
    //
    // Both halves are read here. The column's is `rect(1).y`, the top edge it was laid
    // out at; the strip's is the rectangle the shell was handed. They are the same
    // band or the strip stands over something that is not its column.
    let band = |strip: i64, scale2: f64| {
        let mut b = Bench::at_scales(
            &format!("[layout]\ngap = 0\nmargin = 0\n[appearance]\ntab-strip = {strip}\n"),
            1.0,
            scale2,
        );
        b.born_on(1, 2000.0, MON2);
        b.stack_tabbed(1, 2, 2400.0, MON2);
        let col = b.rect(1).unwrap();
        let hint = b.striped().expect("a tabbed column publishes its strip");
        assert!(close(hint.bottom(), col.y), "{hint:?} does not stand on {col:?}");
        assert!(hint.y >= WORK2.y, "{hint:?} climbs above the layout area");
        (col.y - WORK2.y, hint.h)
    };
    assert_eq!(band(24, 1.0), (24.0, 24.0));
    assert_eq!(band(24, 1.5), (36.0, 36.0));
    // The ceiling is the same one [`Rect::inset`] keeps - a quarter of the layout area,
    // here 100 of WORK2's 400 - and it applies to the drawn rectangle exactly as it
    // applies to the band the column gives up. 150 % is the second way to reach it:
    // 80 logical is 120 device, which is over the ceiling a 100 % screen would not hit.
    assert_eq!(band(120, 1.0), (100.0, 100.0));
    assert_eq!(band(80, 1.5), (100.0, 100.0));
}

// --------------------------------------------------------------------------------
// A margin is not a wall
// --------------------------------------------------------------------------------

#[test]
fn a_column_bleeds_through_the_margin_and_off_the_edge_like_any_other() {
    let mut b = Bench::with("");
    b.born(1, 0.0);
    b.born(2, 500.0);
    b.born(3, 1000.0);
    b.at(600.0, 400.0);

    b.scroll(50);
    // Fifty pixels of scroll through an eight-pixel band: the first column is past the
    // margin, past the work area's own edge, and still on the desktop. The margin
    // guarantees air around the *focused* column and at the ends of the strip - it is
    // not a permanent empty border, which nothing here could draw anyway.
    let a = b.rect(1).unwrap();
    assert!(close(a.x, -42.0), "{a:?}");
    assert!(a.x < WORK.x, "and off the work area entirely");
    assert!(!b.parked(1), "a bleeding column is shown, not parked");
    assert!(close(b.rect(2).unwrap().x, 358.0));
}

#[test]
fn a_column_that_lands_wholly_inside_the_margin_parks_without_a_sliver() {
    let mut b = Bench::with("");
    b.born(1, 0.0);
    b.born(2, 500.0);
    b.born(3, 1000.0);
    b.at(600.0, 400.0);

    // Scrolled until four pixels of the first column are left inside the *work* area
    // and none inside the layout area: it is under the margin and nowhere else.
    b.scroll(396);
    assert!(b.parked(1), "a column inside the margin band is parked");
    let (x, _) = b.placed[&WindowId(1)].position();
    assert!(
        x < DESKTOP.x,
        "parked at {x}: the left monitor's window parks past the left edge {}",
        DESKTOP.x
    );
    assert!(
        !b.placed[&WindowId(1)].carries_size(),
        "a parked window is never given a size"
    );
    // Nothing is left showing in the band: every window still on the desktop has a
    // rectangle that reaches the layout area.
    for id in [1u64, 2, 3] {
        if let Some(r) = b.rect(id) {
            assert!(r.intersects(&AREA), "window {id} shows only in the margin");
        }
    }
    assert!(close(b.rect(2).unwrap().x, 12.0), "the next column is in");
}

// --------------------------------------------------------------------------------
// The curtain
// --------------------------------------------------------------------------------

#[test]
fn the_curtain_is_never_clipped_at_the_layout_areas_edge() {
    let mut b = Bench::with("");
    b.born(1, 0.0);
    b.born(2, 500.0);
    b.born(3, 1000.0);
    b.at(600.0, 400.0);

    b.scroll(346);
    // The stand-in of the departing column travels to the column's **strip**
    // rectangle, which is three hundred pixels past the layout area's left edge and
    // well past the work area's. Nothing on the way out is clipped at a boundary the
    // user cannot see: the curtain is computed on the raw work area, in the shell,
    // from the shell's own copy of the topology - the margin is the model's alone and
    // never crosses the seam.
    let out = b.scroll(50);
    let leaving = participants(&out)
        .into_iter()
        .find(|p| p.id == WindowId(1))
        .expect("the departing column stands in for itself");
    assert!(close(leaving.to.x, 8.0 - 396.0), "{leaving:?}");
    assert!(leaving.to.x < WORK.x);
    assert!(close(leaving.to.w, THIRD), "and at its full width");
}

#[test]
fn a_column_hanging_over_the_monitor_seam_keeps_its_size_and_is_cut_in_a_hint() {
    // A fourth column, so that the strip is longer than the viewport and the far end of
    // it reaches past this monitor's right edge - where the next monitor begins.
    let mut b = Bench::with("");
    for (i, x) in [(1u64, 0.0), (2, 500.0), (3, 1000.0), (4, 1500.0)] {
        b.born(i, x);
    }
    b.at(600.0, 400.0);
    b.scroll(100);

    let straddling = b.rect(4).expect("the far column is on the desktop, not parked");
    assert!(!b.parked(4), "parking it whole is what left a hole: {straddling:?}");
    assert!(close(straddling.w, THIRD), "it keeps its whole width: {straddling:?}");
    assert!(straddling.right() > BOUNDS.right(), "and hangs over the seam: {straddling:?}");
    let cuts = b.cuts(MON);
    let [(id, whole, visible)] = cuts.as_slice() else { panic!("one cut: {cuts:?}") };
    assert_eq!(*id, WindowId(4));
    assert_eq!(*whole, straddling);
    assert!(close(visible.x, straddling.x) && close(visible.right(), BOUNDS.right()));
    assert!(close(visible.y, straddling.y) && close(visible.h, straddling.h));
    assert!(b.cuts(MON2).is_empty());
    // The neighbour is untouched.
    assert!(close(b.rect(3).unwrap().w, THIRD));
}

#[test]
fn both_monitors_crossing_the_same_seam_are_cut_each_on_its_own_side() {
    let mut b = Bench::seamed();
    for (i, x) in [(1u64, 0.0), (2, 400.0), (3, 800.0), (4, 1100.0)] {
        b.born_on(i, x, MON);
    }
    for (i, x) in [(5u64, 1300.0), (6, 1700.0), (7, 2100.0), (8, 2300.0)] {
        b.born_on(i, x, MON2);
    }
    b.at(600.0, 400.0);
    b.scroll(100);
    // The wheel gesture holds its monitor until Mod comes up.
    b.point(PointerInput::ModUp);
    b.at(1900.0, 400.0);
    b.scroll(100);

    let left = b.cuts(MON);
    let right = b.cuts(MON2);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(right.len(), 1, "{right:?}");
    assert!(close(left[0].2.right(), SEAM_X), "{left:?}");
    assert!(close(right[0].2.x, SEAM_X), "{right:?}");
    assert!(left[0].1.right() > SEAM_X && right[0].1.x < SEAM_X);
}

#[test]
fn a_column_hanging_over_a_monitors_left_seam_is_cut_at_its_left_edge() {
    // Both edges of the visible part are cut at the monitor by the same two `max`/`min`;
    // a column wider than its monitor needs a window that refuses its width, which this
    // bench cannot stage, so only the left edge is driven here.
    let mut b = Bench::seamed();
    for (i, x) in [(1u64, 1300.0), (2, 1800.0), (3, 2100.0)] {
        b.born_on(i, x, MON2);
    }
    b.focus(2, MON2);
    b.at(1900.0, 400.0);
    b.scroll(50);
    let cuts = b.cuts(MON2);
    assert_eq!(cuts.len(), 1, "{cuts:?}");
    assert_eq!(cuts[0].0, WindowId(1));
    assert!(cuts[0].1.x < SEAM_X && close(cuts[0].2.x, SEAM_X), "{cuts:?}");
    assert!(close(cuts[0].2.right(), cuts[0].1.right()), "{cuts:?}");
}

#[test]
fn a_column_wholly_past_the_seam_parks_by_its_whole_width_with_no_cut() {
    let mut b = Bench::with("");
    for (i, x) in [(1u64, 0.0), (2, 500.0), (3, 1000.0), (4, 1500.0), (5, 2000.0)] {
        b.born(i, x);
    }
    b.at(600.0, 400.0);
    b.scroll(100);
    assert!(b.parked(5));
    assert!(b.cuts(MON).iter().all(|c| c.0 != WindowId(5)));
}

#[test]
fn a_seam_between_monitors_of_different_scale_keeps_the_resize_clip_and_no_cut() {
    let mut b = Bench::at_scales("", 1.0, 2.0);
    for (i, x) in [(1u64, 0.0), (2, 500.0), (3, 1000.0), (4, 1500.0)] {
        b.born(i, x);
    }
    b.at(600.0, 400.0);
    b.scroll(100);
    let r = b.rect(4).expect("present");
    assert!(r.w < THIRD && close(r.right(), AREA.right()), "{r:?}");
    assert!(b.cuts(MON).is_empty());
}

#[test]
fn the_ring_of_a_crossing_window_is_drawn_around_its_visible_part() {
    let mut b = Bench::with("");
    for (i, x) in [(1u64, 0.0), (2, 500.0), (3, 1000.0), (4, 1500.0)] {
        b.born(i, x);
    }
    b.at(600.0, 400.0);
    b.focus(4, MON);
    // Focus scrolled it fully into view; the wheel pushes it back over the seam.
    b.point(PointerInput::Wheel { shift: false, horizontal: true, delta: -STEP });
    let ring = b.overlays[&MON]
        .iter()
        .find_map(|h| match h {
            OverlayHint::FocusRing { rect, .. } => Some(*rect),
            _ => None,
        })
        .expect("a ring");
    assert!(close(ring.right(), BOUNDS.right()), "{ring:?}");
}

#[test]
fn a_seam_keeps_the_cut_when_only_a_monitor_beyond_the_neighbour_differs_in_scale() {
    // Scale is a property of the seam crossed, not of the desktop.
    let mut b = Bench::row(&[(MON, 1.0), (MON2, 1.0), (MonitorId(3), 2.0)]);
    for (i, x) in [(1u64, 0.0), (2, 400.0), (3, 800.0), (4, 1100.0)] {
        b.born_on(i, x, MON);
    }
    b.at(600.0, 400.0);
    b.scroll(100);
    let cuts = b.cuts(MON);
    assert_eq!(cuts.len(), 1, "{cuts:?}");
    assert!(cuts[0].1.right() > SEAM_X && close(cuts[0].2.right(), SEAM_X), "{cuts:?}");
}

#[test]
fn a_float_over_the_seam_is_not_cut() {
    let mut b = Bench::seamed();
    b.born_on(1, 1000.0, MON);
    b.focus(1, MON);
    b.press(Action::ToggleWindowFloating);
    assert!(b.cuts(MON).is_empty() && b.cuts(MON2).is_empty());
}

#[test]
fn a_hidden_tab_over_the_seam_is_not_cut() {
    let mut b = Bench::seamed();
    b.born_on(1, 0.0, MON);
    b.born_on(2, 400.0, MON);
    b.born_on(3, 800.0, MON);
    b.born_on(4, 1100.0, MON);
    b.stack_tabbed(4, 5, 1100.0, MON);
    b.at(600.0, 400.0);
    let mut ids: Vec<WindowId> = Vec::new();
    for _ in 0..12 {
        // Focus left the strip scrolled to the tab; the wheel pushes it back over the seam.
        b.point(PointerInput::Wheel { shift: false, horizontal: true, delta: -STEP });
        ids = b.cuts(MON).iter().map(|c| c.0).collect();
        if !ids.is_empty() {
            break;
        }
    }
    // `stack_tabbed` leaves the first window the visible tab; the second is behind it.
    assert_eq!(ids, vec![WindowId(4)], "only the visible tab is cut");
}

// --------------------------------------------------------------------------------
// Margin per side
// --------------------------------------------------------------------------------

#[test]
fn a_table_margin_insets_each_side_by_its_own_number() {
    let mut b = Bench::with("[layout]\nmargin = { left = 40, right = 10, top = 20, bottom = 0 }\n");
    b.born(1, 0.0);
    let r = b.rect(1).unwrap();
    assert!(close(r.x, 40.0) && close(r.y, 20.0), "{r:?}");
    assert!(close(WORK.bottom() - r.bottom(), 0.0), "{r:?}");
    // A third of the layout area, which is 1208 - 40 - 10 wide, at the default gap.
    assert!(close(r.w, (1158.0 + 8.0) / 3.0 - 8.0), "{r:?}");
}

#[test]
fn a_side_margin_is_how_far_the_neighbour_peeks() {
    // A full-width column fills the layout area exactly, so with no gap the column
    // beside it starts exactly where the side margin begins: the number typed.
    let text = "[layout]\ngap = 0\nmargin = { left = 8, right = 60, top = 8, bottom = 8 }\n[window]\ndefault-width = \"full\"\n";
    let mut b = Bench::with(text);
    b.born(1, 0.0);
    let r = b.rect(1).unwrap();
    assert!(close(r.x, 8.0) && close(WORK.right() - r.right(), 60.0), "{r:?}");
}

#[test]
fn a_margin_change_re_lays_the_strip_on_its_new_sides() {
    let mut b = Bench::with("");
    b.born(1, 0.0);
    assert!(close(b.rect(1).unwrap().x, 8.0));
    let out = b.feed(DomainEvent::Configured {
        config: Box::new(Config::parse("[layout]\nmargin = { left = 50 }\n")),
        at_ms: 5_000,
    });
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::Batch(_))), "the strip moved");
    assert!(close(b.rect(1).unwrap().x, 50.0));
}

#[test]
fn a_margin_change_glides_the_strip_on_the_strips_spring() {
    let mut b = Bench::with("");
    b.born(1, 0.0);
    let out = b.feed(DomainEvent::Configured {
        config: Box::new(Config::parse("[layout]
margin = { left = 50 }
")),
        at_ms: 5_000,
    });
    let curtain = out.iter().find_map(|i| match i {
        PlacementIntent::RaiseCurtain { participants, motion, .. } => Some((participants.clone(), *motion)),
        _ => None,
    });
    let (p, motion) = curtain.expect("the move is a glide, not a jump");
    assert_eq!(motion, niriwin::model::intents::Motion::Strip);
    let one = p.iter().find(|p| p.id == WindowId(1)).expect("the window travels");
    assert!(close(one.from.x, 8.0) && close(one.to.x, 50.0), "{one:?}");
}

// --------------------------------------------------------------------------------
// Audit 2026-11: a margin change keeps the focused column inside the new area
// --------------------------------------------------------------------------------

/// The focused column flush against the right end of the strip must not be left
/// inside the right margin band when that margin grows: the strip re-follows focus.
#[test]
fn a_growing_right_margin_pulls_the_focused_end_column_inside() {
    let mut b = Bench::with("[layout]\nmargin = { right = 8 }\n");
    for id in 1..=4 {
        b.born(id, 0.0);
    }
    b.press(Action::FocusColumnLast);
    let before = b.rect(4).unwrap();
    assert!(close(before.right(), WORK.right() - 8.0), "the end column sits flush: {before:?}");
    b.feed(DomainEvent::Configured {
        config: Box::new(Config::parse("[layout]\nmargin = { right = 200 }\n")),
        at_ms: 5_000,
    });
    let after = b.rect(4).unwrap();
    assert!(after.right() <= WORK.right() - 200.0 + 1e-6, "focused column in the margin band: {after:?}");
}

/// The same with the left margin and the focused column at the start of the strip.
#[test]
fn a_growing_left_margin_pulls_the_focused_first_column_inside() {
    let mut b = Bench::with("");
    for id in 1..=4 {
        b.born(id, 0.0);
    }
    b.press(Action::FocusColumnFirst);
    b.feed(DomainEvent::Configured {
        config: Box::new(Config::parse("[layout]\nmargin = { left = 200 }\n")),
        at_ms: 5_000,
    });
    let r = b.rect(1).unwrap();
    assert!(r.x >= 200.0 - 1e-6, "focused column in the margin band: {r:?}");
}

/// Audit 2026-11 (F-LAY-6): at 125 % a gap of 7 is 8.75 device pixels. Edges are rounded
/// one by one, so the air between neighbours came out 8 or 9 by turns. Every gap between
/// neighbouring columns is the same whole number of pixels.
#[test]
fn every_gap_is_the_same_whole_number_of_pixels_at_a_fractional_scale() {
    let mut b = Bench::at_scales("[layout]\ngap = 7\nmargin = 9\n[window]\ndefault-width = \"0.25\"\n", 1.25, 1.0);
    for id in 1..=4 {
        b.born(id, 0.0);
    }
    b.press(Action::FocusColumnFirst);
    let r: Vec<Rect> = (1..=4).filter_map(|id| b.rect(id)).collect();
    assert_eq!(r.len(), 4, "four columns on screen: {r:?}");
    let mut xs: Vec<(f64, f64)> = r.iter().map(|r| (r.x, r.right())).collect();
    xs.sort_by(|a, b| a.0.total_cmp(&b.0));
    // What the shell does with a rectangle (`Rect::clip`): each edge rounded on its own.
    let gaps: Vec<f64> = xs.windows(2).map(|w| w[1].0.round() - w[0].1.round()).collect();
    assert!(gaps.windows(2).all(|g| g[0] == g[1]), "uneven air between columns: {gaps:?} from {xs:?}");
}
