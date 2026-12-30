//! The hot corner: the pointer arriving on a monitor's corner pixel toggles overview.
//! Events in (`DomainEvent::Cursor` and friends), `Layout::overview_open` and the config
//! out; no shell.

use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::{Config, CornerEffects, Corners, MonitorCorners};
use niriwin::model::intents::PlacementIntent;
use niriwin::model::events::{
    ContentDragEvent, DomainEvent, DragEndCause, MonitorDesc, MouseButton, PointerInput,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::layout::Layout;
use niriwin::model::settings::{self, Value};

const A: MonitorId = MonitorId(1);
const B: MonitorId = MonitorId(2);

struct Bench {
    layout: Layout,
    t: u64,
}

impl Bench {
    fn new(edit: impl FnOnce(&mut Config)) -> Bench {
        let mut b = Bench { layout: Layout::new(64), t: 1 };
        let mon = |id, key: &str, bounds| MonitorDesc {
            id,
            key: Some(key.into()),
            bounds,
            work_area: bounds,
            scale: 1.0,
            primary: id == A,
        };
        let (ra, rb) = (Rect::new(0.0, 0.0, 1200.0, 900.0), Rect::new(1200.0, 0.0, 800.0, 600.0));
        b.feed(DomainEvent::Topology {
            monitors: vec![mon(A, "KEY-A", ra), mon(B, "KEY-B", rb)],
            desktop: ra.union(rb),
            at_ms: 0,
        });
        let mut c = Config::default();
        edit(&mut c);
        b.feed(DomainEvent::Configured { config: Box::new(c), at_ms: 1 });
        b.feed(DomainEvent::WindowObserved {
            attrs: WindowAttrs {
                id: WindowId(1),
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
            frame: Rect::new(100.0, 100.0, 400.0, 600.0),
            minimized: false,
            monitor: A,
            at_ms: 2,
        });
        b
    }

    fn feed(&mut self, e: DomainEvent) {
        self.layout.handle(&e);
    }

    fn at(&mut self, p: (f64, f64)) {
        self.at_fs(p, vec![]);
    }

    fn at_fs(&mut self, at: (f64, f64), fullscreen: Vec<MonitorId>) {
        self.t += 10;
        self.feed(DomainEvent::Cursor { at, fullscreen, at_ms: self.t });
    }

    /// The corner effects the model asked for on this position, if any.
    fn flash(&mut self, at: (f64, f64)) -> Option<(Rect, usize, CornerEffects)> {
        self.t += 10;
        let out = self.layout.handle(&DomainEvent::Cursor { at, fullscreen: vec![], at_ms: self.t });
        out.into_iter().find_map(|i| match i {
            PlacementIntent::CornerFlash { bounds, corner, effects, .. } => Some((bounds, corner, effects)),
            _ => None,
        })
    }

    fn open(&self) -> bool {
        self.layout.overview_open()
    }
}

const TL: (f64, f64) = (0.0, 0.0);
const MID: (f64, f64) = (600.0, 400.0);

#[test]
fn arrival_toggles_overview_both_ways_once_and_leaving_re_arms() {
    let mut b = Bench::new(|_| {});
    b.at(MID);
    assert!(!b.open());
    b.at(TL);
    assert!(b.open(), "arrival opens");
    b.at(TL);
    b.at(TL);
    assert!(b.open(), "resting fires once");
    b.at(MID);
    assert!(b.open(), "leaving alone does nothing");
    b.at(TL);
    assert!(!b.open(), "the next arrival closes");
    b.at((1.0, 0.0));
    assert!(!b.open(), "only the single outermost pixel counts");
}

/// The hook reports the pointer unclipped: a hand pushing into the corner reads beyond the
/// screen, and a resting hand jitters a pixel or two inward. Neither is a departure.
#[test]
fn a_pointer_held_in_the_corner_jittering_past_and_beside_it_fires_once() {
    let mut b = Bench::new(|_| {});
    b.at(MID);
    b.at(TL);
    assert!(b.open(), "arrival opens");
    for p in [(-3.0, -2.0), TL, (1.0, 0.0), TL, (-1.0, 0.0), (0.0, 2.0), TL, (-5.0, 3.0), TL] {
        b.at(p);
        assert!(b.open(), "jitter at {p:?} is not a new arrival");
    }
    b.at((40.0, 40.0));
    b.at(TL);
    assert!(!b.open(), "a real departure re-arms");
}

#[test]
fn the_other_corners_are_off_until_switched_on_and_reach_the_last_pixel() {
    let mut b = Bench::new(|_| {});
    b.at((1199.0, 899.0));
    assert!(!b.open());
    let mut b = Bench::new(|c| c.hot_corners = Corners(0b1000));
    b.at(TL);
    assert!(!b.open());
    b.at((1199.0, 899.0));
    assert!(b.open(), "bottom-right is the monitor's last pixel");
}

#[test]
fn fullscreen_in_front_silences_the_corner_even_after_it_ends_under_a_resting_pointer() {
    let mut b = Bench::new(|_| {});
    b.at_fs(TL, vec![A]);
    assert!(!b.open());
    b.at_fs(TL, vec![]);
    assert!(!b.open(), "no new arrival");
    b.at_fs(MID, vec![B]);
    b.at_fs(TL, vec![B]);
    assert!(b.open(), "fullscreen on another monitor does not silence this one");
}

#[test]
fn a_monitor_s_off_and_own_set_override_the_global_set() {
    let off = |c: &mut Config| c.monitors = vec![MonitorCorners { key: "key-a".into(), corners: Corners(0) }];
    let off = |c: &mut Config| {
        off(c);
        c.hot_corners = Corners(0b0011);
    };
    let mut b = Bench::new(off);
    b.at(TL);
    assert!(!b.open(), "off empties the monitor's set");
    b.at((1999.0, 0.0));
    assert!(b.open(), "the other monitor still has the global set");

    let mut b = Bench::new(|c| c.monitors = vec![MonitorCorners { key: "KEY-A".into(), corners: Corners(0b1000) }]);
    b.at(TL);
    assert!(!b.open(), "its own set replaces the global one");
    b.at((1199.0, 899.0));
    assert!(b.open());
}

#[test]
fn it_fires_during_a_content_drag_and_a_drag_frame() {
    let mut b = Bench::new(|_| {});
    b.feed(DomainEvent::ContentDrag { event: ContentDragEvent::Enter { monitor: A, shelvable: false }, at_ms: 5 });
    b.at(TL);
    assert!(b.open(), "mid content drag");

    let mut b = Bench::new(|_| {});
    b.feed(DomainEvent::DragStarted { id: WindowId(1), at_ms: 5 });
    b.at(TL);
    assert!(b.open(), "mid drag frame");
    b.feed(DomainEvent::DragEnded { id: WindowId(1), cause: DragEndCause::ButtonUp, drop_point: TL, at_ms: 900 });
}

#[test]
fn it_is_silent_during_a_resize_gesture() {
    let mut b = Bench::new(|_| {});
    b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 600.0, y: 400.0 }, at_ms: 5 });
    b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down: true }, at_ms: 6 });
    b.at(TL);
    assert!(!b.open());
    b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down: false }, at_ms: 7 });
    b.at(MID);
    b.at(TL);
    assert!(b.open());
}

#[test]
fn the_file_spells_hot_corners_and_monitor_overrides() {
    assert_eq!(Config::parse("").hot_corners, Corners::TOP_LEFT);
    assert_eq!(Config::parse("hot-corners = \"off\"").hot_corners, Corners(0));
    assert_eq!(Config::parse("hot-corners = [\"top-right\", \"bottom-left\"]").hot_corners, Corners(0b0110));
    let c = Config::parse("[[monitor]]\nkey = \"K\"\nhot-corners = \"off\"\n[[monitor]]\nkey = \"L\"\nhot-corners = [\"bottom-right\"]\n");
    assert_eq!(
        c.monitors,
        vec![
            MonitorCorners { key: "K".into(), corners: Corners(0) },
            MonitorCorners { key: "L".into(), corners: Corners(0b1000) },
        ]
    );
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    assert!(!Config::parse("hot-corners = [\"middle\"]").diagnostics.is_empty());
}

#[test]
fn four_checkboxes_edit_and_save_as_one_list_and_keep_the_monitor_sections() {
    let ids = ["hot-corners.top-left", "hot-corners.top-right", "hot-corners.bottom-left", "hot-corners.bottom-right"];
    let mut cfg = Config::default();
    assert_eq!(settings::value_of(&cfg, ids[0]).map(|v| v.shown()), Some("true".into()));
    assert!(settings::edit(&mut cfg, ids[3], &Value::Flag(true)));
    assert!(settings::edit(&mut cfg, ids[0], &Value::Flag(false)));
    assert_eq!(cfg.hot_corners, Corners(0b1000));
    let hand = "[[monitor]]\nkey = \"K\"\nhot-corners = \"off\"\n";
    let out = settings::save(&cfg, hand).unwrap();
    assert!(out.contains("hot-corners = [\"bottom-right\"]"), "{out}");
    assert!(out.contains("key = \"K\""), "{out}");
    assert_eq!(Config::parse(&out).hot_corners, Corners(0b1000));
    assert_eq!(settings::save(&Config::default(), "").unwrap(), "", "the default writes nothing");
}

#[test]
fn it_is_silent_while_a_right_button_pan_holds_overview() {
    use niriwin::model::events::PointerPhase;
    let mut b = Bench::new(|_| {});
    b.layout.toggle_overview(100);
    let r = b.layout.overview_rows().iter().flat_map(|r| &r.columns).flat_map(|c| &c.tiles).next().expect("tile").rect;
    let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let pan = |b: &mut Bench, phase, at| {
        b.t += 10;
        let at_ms = b.t;
        b.feed(DomainEvent::OverviewPan { button: MouseButton::Right, phase, at, at_ms });
    };
    pan(&mut b, PointerPhase::Down, at);
    b.at(TL);
    assert!(b.open(), "the pan owns the press");
    pan(&mut b, PointerPhase::Up, at);
    b.at(MID);
    b.at(TL);
    assert!(!b.open(), "after the pan the corner closes overview");
}

#[test]
fn a_firing_corner_asks_for_its_effects_on_that_monitor_and_corner() {
    let mut b = Bench::new(|c| c.hot_corners = Corners(0b1001));
    b.at(MID);
    assert_eq!(b.flash(TL), Some((Rect::new(0.0, 0.0, 1200.0, 900.0), 0, CornerEffects::RIPPLE)), "the default is the ripple");
    assert_eq!(b.flash(TL), None, "resting asks nothing");
    b.at(MID);
    assert_eq!(b.flash((1199.0, 899.0)).map(|f| f.1), Some(3), "bottom-right");
    b.at(MID);
    assert_eq!(b.flash((1199.0, 0.0)), None, "a corner off the set flashes nothing");

    let mut b = Bench::new(|c| c.corner_effects = CornerEffects(0b10_1010));
    b.at(MID);
    assert_eq!(b.flash(TL).map(|f| f.2), Some(CornerEffects(0b10_1010)), "several at once");

    let mut b = Bench::new(|c| c.corner_effects = CornerEffects(0));
    b.at(MID);
    assert_eq!(b.flash(TL), None, "none chosen: no flash");
    assert!(b.open(), "and the corner still works");

    let mut b = Bench::new(|_| {});
    b.at(MID);
    b.t += 10;
    let out = b.layout.handle(&DomainEvent::Cursor { at: TL, fullscreen: vec![A], at_ms: b.t });
    assert!(!out.iter().any(|i| matches!(i, PlacementIntent::CornerFlash { .. })), "a silenced corner flashes nothing");
}

#[test]
fn the_file_spells_corner_effects_as_a_list_and_six_checkboxes_edit_it() {
    assert_eq!(Config::parse("").corner_effects, CornerEffects::RIPPLE);
    assert_eq!(Config::parse("hot-corner-effects = \"off\"").corner_effects, CornerEffects(0));
    let all = "hot-corner-effects = [\"ripple\", \"glow\", \"sweep\", \"arc\", \"sparks\", \"wash\"]";
    assert_eq!(Config::parse(all).corner_effects, CornerEffects(0b11_1111));
    assert!(Config::parse(all).diagnostics.is_empty());
    assert!(!Config::parse("hot-corner-effects = [\"confetti\"]").diagnostics.is_empty());

    let ids = [
        "hot-corner-effects.ripple",
        "hot-corner-effects.glow",
        "hot-corner-effects.sweep",
        "hot-corner-effects.arc",
        "hot-corner-effects.sparks",
        "hot-corner-effects.wash",
    ];
    let mut cfg = Config::default();
    assert_eq!(settings::value_of(&cfg, ids[0]).map(|v| v.shown()), Some("true".into()));
    assert_eq!(settings::value_of(&cfg, ids[5]).map(|v| v.shown()), Some("false".into()));
    assert!(settings::edit(&mut cfg, ids[0], &Value::Flag(false)));
    assert!(settings::edit(&mut cfg, ids[2], &Value::Flag(true)));
    assert!(settings::edit(&mut cfg, ids[4], &Value::Flag(true)));
    assert_eq!(cfg.corner_effects, CornerEffects(0b01_0100));
    let out = settings::save(&cfg, "").unwrap();
    assert!(out.contains("hot-corner-effects = [\"sweep\", \"sparks\"]"), "{out}");
    assert_eq!(Config::parse(&out).corner_effects, CornerEffects(0b01_0100));
    cfg.corner_effects = CornerEffects(0);
    assert!(settings::save(&cfg, "").unwrap().contains("hot-corner-effects = \"off\""));
}

/// Audit 2026-11 (F-OVR-1): side by side, A's top-right and B's top-left pixels touch.
/// Sliding along the top edge across the seam passes through both; neither is a corner
/// of the desktop, so neither fires, whatever set is switched on.
#[test]
fn the_pixels_at_the_seam_between_monitors_are_not_corners() {
    let mut b = Bench::new(|c| c.hot_corners = Corners(0b1111));
    for p in [(1198.0, 0.0), (1199.0, 0.0), (1200.0, 0.0), (1201.0, 0.0)] {
        b.at(p);
        assert!(!b.open(), "sliding across the seam at {p:?} toggled overview");
    }
    b.at(MID);
    b.at((1200.0, 599.0));
    assert!(!b.open(), "B's bottom-left sits against A's side");
    b.at(MID);
    b.at((1999.0, 0.0));
    assert!(b.open(), "B's top-right is a corner of the desktop");
}

/// Audit 2026-11 (F-OVR-2): a right-button pan still held when overview closes (a chord,
/// Esc) loses its release to the closed session. The corner must not stay silent for good.
#[test]
fn closing_overview_mid_pan_does_not_silence_the_corner_for_good() {
    use niriwin::model::events::PointerPhase;
    let mut b = Bench::new(|_| {});
    b.layout.toggle_overview(100);
    let r = b.layout.overview_rows().iter().flat_map(|r| &r.columns).flat_map(|c| &c.tiles).next().expect("tile").rect;
    let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    b.t += 10;
    b.feed(DomainEvent::OverviewPan { button: MouseButton::Right, phase: PointerPhase::Down, at, at_ms: b.t });
    b.t += 10;
    b.layout.toggle_overview(b.t);
    assert!(!b.open(), "closed by the chord");
    b.t += 10;
    b.feed(DomainEvent::OverviewPan { button: MouseButton::Right, phase: PointerPhase::Up, at, at_ms: b.t });
    b.at(MID);
    b.at(TL);
    assert!(b.open(), "the corner works again after the session that held the pan closed");
}

/// **The hook tells of the moves by a corner alone** (and the first one away): the corner answers them as it
/// would answer every move, and a hand crossing the desk wakes nobody.
#[test]
fn a_corner_told_only_of_the_moves_by_it_answers_the_same() {
    use niriwin::model::layout::corner_hears;
    let all = |c: &mut Config| c.hot_corners = Corners(0b1111);
    let (mut every, mut told) = (Bench::new(all), Bench::new(all));
    let screens = [Rect::new(0.0, 0.0, 1200.0, 900.0), Rect::new(1200.0, 0.0, 800.0, 600.0)];
    // A walk of a hand between the corners, the seam, past the edges and the middle, in steps of 7 px.
    let stops = [MID, TL, (-6.0, -6.0), (3.0, 2.0), TL, MID, (1199.0, 899.0), (1203.0, 905.0), MID, (1199.0, 0.0), (1200.0, 0.0), (1999.0, 0.0), (1990.0, 9.0), (1999.0, 0.0), MID, TL, (17.0, 17.0), TL];
    let (mut last, mut woken, mut moves) = (true, 0, 0);
    for leg in stops.windows(2) {
        let (a, b) = (leg[0], leg[1]);
        let n = ((b.0 - a.0).hypot(b.1 - a.1) / 7.0).ceil().max(1.0);
        for i in 1..=n as i32 {
            let k = i as f64 / n;
            let p = if i as f64 == n { b } else { (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k) };
            every.at(p);
            let hears = corner_hears(p, &screens);
            if std::mem::replace(&mut last, hears) || hears {
                told.at(p);
                woken += 1;
            }
            moves += 1;
            assert_eq!(every.open(), told.open(), "at {p:?}");
        }
    }
    assert!(woken * 5 < moves, "{woken} of {moves} moves woke the pump");
}
