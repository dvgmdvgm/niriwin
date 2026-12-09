//! **Window opacity from the config file**: layout in, `Opacity` intents out.
//!
//! The shell's layered-alpha call is not tested here (it is checked by eye); what the model
//! decides is: which window gets which percent, and that it is said once per change.

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::PlacementIntent;
use niriwin::model::layout::Layout;
use niriwin::model::settings;

const MON: MonitorId = MonitorId(1);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
const NO_AIR: &str = "[layout]\ngap = 0\nmargin = 0\n\
                      [bindings]\ntoggle-full-width = \"Alt+M\"\ntoggle-window-floating = \"Win+B\"\n\
                      [appearance]\nring = 0\ntab-strip = 0\n";

struct Bench {
    layout: Layout,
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
        identity: Default::default(),
    }
}

/// The percents said in `out`, in order, as `(window, percent)`.
fn said(out: &[PlacementIntent]) -> Vec<(u64, u8)> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::Opacity { id, percent } => Some((id.0, *percent)),
            _ => None,
        })
        .collect()
}

impl Bench {
    fn with(window: &str) -> Bench {
        let mut layout = Layout::new(64);
        layout.configure(&Config::parse(&format!("{NO_AIR}[window]\n{window}")), &[]);
        let mut b = Bench { layout };
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc {
                id: MON,
                bounds: Rect::new(0.0, 0.0, 1200.0, 940.0),
                work_area: WORK,
                scale: 1.0,
                primary: true,
                key: None,
            }],
            desktop: Rect::new(0.0, 0.0, 1200.0, 940.0),
            at_ms: 0,
        });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        self.layout.handle(&event)
    }

    fn born(&mut self, id: u64, x: f64, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(x, 100.0, 400.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms,
        })
    }

    fn focus(&mut self, id: u64, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::FocusObserved { id: WindowId(id), monitor: MON, has_owner: false, at_ms })
    }

    fn press(&mut self, action: Action, at_ms: u64) -> Vec<PlacementIntent> {
        for modifiers in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let chord = Chord { vk, modifiers };
                if self.layout.bindings().action(chord) == Some(action) {
                    return self.feed(DomainEvent::Key { chord, at_ms });
                }
            }
        }
        panic!("{action} is not bound");
    }

    fn reload(&mut self, window: &str, at_ms: u64) -> Vec<PlacementIntent> {
        let config = Config::parse(&format!("{NO_AIR}[window]\n{window}"));
        self.feed(DomainEvent::Configured { config: Box::new(config), at_ms })
    }
}

#[test]
fn at_the_defaults_nothing_is_ever_said() {
    let mut b = Bench::with("");
    let mut all = b.born(1, 0.0, 1);
    all.extend(b.born(2, 500.0, 2));
    all.extend(b.focus(1, 10));
    all.extend(b.focus(2, 20));
    assert_eq!(said(&all), vec![]);
}

#[test]
fn focus_moves_the_active_value_to_the_new_window_and_the_inactive_to_the_old() {
    let mut b = Bench::with("active-opacity = 90\ninactive-opacity = 50\n");
    let out = b.born(1, 0.0, 1);
    // Born unfocused, so it is "the rest" at once.
    assert_eq!(said(&out), vec![(1, 50)]);
    let out = b.focus(1, 10);
    assert_eq!(said(&out), vec![(1, 90)]);
    let out = b.born(2, 500.0, 20);
    assert!(said(&out).contains(&(2, 50)) || said(&out).contains(&(2, 90)), "{out:?}");
    let out = b.focus(2, 30);
    assert_eq!(said(&out), vec![(1, 50), (2, 90)]);
    // Said once: the same focus again says nothing.
    assert_eq!(said(&b.focus(2, 40)), vec![]);
}

#[test]
fn a_reload_reapplies_to_every_open_window_and_only_what_changed() {
    let mut b = Bench::with("inactive-opacity = 50\n");
    b.born(1, 0.0, 1);
    b.born(2, 500.0, 2);
    b.focus(1, 10);
    let out = b.reload("inactive-opacity = 70\n", 20);
    assert_eq!(said(&out), vec![(2, 70)]);
    let out = b.reload("inactive-opacity = 70\n", 30);
    assert_eq!(said(&out), vec![]);
    let out = b.reload("", 40);
    assert_eq!(said(&out), vec![(2, 100)]);
}

#[test]
fn a_window_covering_its_monitor_is_opaque_whatever_the_globals_say() {
    let mut b = Bench::with("active-opacity = 60\ninactive-opacity = 40\n");
    b.born(1, 0.0, 1);
    b.focus(1, 10);
    let out = b.press(Action::ToggleFullWidth, 20);
    assert_eq!(said(&out), vec![(1, 100)]);
    // Leaving the cover brings the configured value back.
    let out = b.press(Action::ToggleFullWidth, 30);
    assert_eq!(said(&out), vec![(1, 60)]);
}

#[test]
fn floating_windows_follow_the_same_globals() {
    let mut b = Bench::with("active-opacity = 80\ninactive-opacity = 40\n");
    b.born(1, 0.0, 1);
    b.born(2, 500.0, 2);
    b.focus(2, 10);
    b.press(Action::ToggleWindowFloating, 20);
    let out = b.focus(1, 30);
    let mut got = said(&out);
    got.sort();
    assert_eq!(got, vec![(1, 80), (2, 40)]);
}

// ------------------------------------------------------------------------ curtain stand-ins

/// `(window, opacity)` of every stand-in the curtain was raised with in `out`.
fn stand_ins(out: &[PlacementIntent]) -> Vec<(u64, u8)> {
    let mut got: Vec<_> = out
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::RaiseCurtain { participants, .. } => Some(participants),
            _ => None,
        })
        .flatten()
        .map(|p| (p.id.0, p.opacity))
        .collect();
    got.sort();
    got
}

#[test]
fn stand_ins_carry_the_effective_opacity_and_the_covering_one_is_100() {
    let mut b = Bench::with("active-opacity = 80\ninactive-opacity = 40\n");
    b.born(1, 0.0, 1);
    b.born(2, 500.0, 2);
    b.focus(1, 10);
    let out = b.press(Action::ToggleFullWidth, 20);
    assert_eq!(stand_ins(&out), vec![(1, 100), (2, 40)]);
    let out = b.press(Action::ToggleFullWidth, 30);
    assert_eq!(stand_ins(&out), vec![(1, 80), (2, 40)]);
}

// ----------------------------------------------------------------------------- config

#[test]
fn both_keys_default_to_100() {
    let cfg = Config::default();
    assert_eq!((cfg.active_opacity, cfg.inactive_opacity), (100, 100));
}

#[test]
fn out_of_range_values_are_clamped_with_a_diagnostic() {
    let cfg = Config::parse("[window]\nactive-opacity = 5\ninactive-opacity = 250\n");
    assert_eq!((cfg.active_opacity, cfg.inactive_opacity), (20, 100));
    assert_eq!(cfg.diagnostics.len(), 2, "{:?}", cfg.diagnostics);
    let cfg = Config::parse("[window]\nactive-opacity = 20\ninactive-opacity = 100\n");
    assert_eq!((cfg.active_opacity, cfg.inactive_opacity), (20, 100));
    assert_eq!(cfg.diagnostics, vec![]);
    // A word is no number: the default stays and it is said.
    let cfg = Config::parse("[window]\nactive-opacity = \"half\"\n");
    assert_eq!(cfg.active_opacity, 100);
    assert_eq!(cfg.diagnostics.len(), 1);
}

#[test]
fn a_save_writes_the_keys_surgically() {
    let text = "# mine\n[window]\ncorners = \"small\"   # keep\nactive-opacity = 90 # hi\n";
    let cfg = Config { active_opacity: 70, inactive_opacity: 55, ..Config::parse(text) };
    let out = settings::save(&cfg, text).unwrap();
    assert!(out.contains("# mine\n"), "{out}");
    assert!(out.contains("corners = \"small\"   # keep"), "{out}");
    assert!(out.contains("active-opacity = 70 # hi"), "{out}");
    assert!(out.contains("inactive-opacity = 55"), "{out}");
    let back = Config::parse(&out);
    assert_eq!((back.active_opacity, back.inactive_opacity), (70, 55));
    assert_eq!(back.diagnostics, vec![]);
    // Untouched defaults write nothing.
    assert_eq!(settings::save(&Config::default(), "").as_deref(), Some(""));
}

// ----------------------------------------------------------------------------- rules

use niriwin::model::attrs::Identity;

fn titled(id: u64, title: &str) -> WindowAttrs {
    let identity = Identity { class: None, exe: Some("C:\\a\\chrome.exe".into()), title: Some(title.into()) };
    WindowAttrs { identity, ..attrs(id) }
}

fn observe(b: &mut Bench, a: WindowAttrs, x: f64, at_ms: u64) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::WindowObserved { attrs: a, frame: Rect::new(x, 100.0, 400.0, 600.0), minimized: false, monitor: MON, at_ms })
}

fn with_rules(rules: &str) -> Bench {
    let mut b = Bench::with("");
    let text = format!("{NO_AIR}[window]\ninactive-opacity = 60\n{rules}");
    b.feed(DomainEvent::Configured { config: Box::new(Config::parse(&text)), at_ms: 1 });
    b
}

#[test]
fn rule_keys_parse_clamp_and_stay_unset_when_absent() {
    let cfg = Config::parse(
        "[[window-rule]]\nactive-opacity = 5\n[[window-rule]]\ninactive-opacity = 70\n[[window-rule]]\nactive-opacity = \"x\"\n",
    );
    let p: Vec<_> = cfg.rules.iter().map(|r| (r.properties.active_opacity, r.properties.inactive_opacity)).collect();
    assert_eq!(p, vec![(Some(20), None), (None, Some(70)), (None, None)]);
    assert_eq!(cfg.diagnostics.len(), 2, "{:?}", cfg.diagnostics);
}

#[test]
fn first_rule_wins_per_key_and_an_unset_key_falls_to_the_global() {
    let mut b = with_rules(
        "[[window-rule]]\nmatch = { exe-ends-with = \"chrome.exe\" }\nactive-opacity = 90\n\
         [[window-rule]]\nactive-opacity = 30\ninactive-opacity = 40\n",
    );
    // Unfocused: the first rule never wrote inactive, the second did.
    assert_eq!(said(&observe(&mut b, titled(1, "t"), 0.0, 2)), vec![(1, 40)]);
    assert_eq!(said(&b.focus(1, 10)), vec![(1, 90)]);
    // Where no rule wrote a key, the global answers.
    let mut b = with_rules("[[window-rule]]\nmatch = { exe-ends-with = \"chrome.exe\" }\nactive-opacity = 90\n");
    assert_eq!(said(&observe(&mut b, titled(1, "t"), 0.0, 2)), vec![(1, 60)]);
}

#[test]
fn a_title_change_flips_the_rule_at_once_and_nothing_is_latched() {
    let mut b = with_rules("[[window-rule]]\nmatch = { title-contains = \"YouTube\" }\ninactive-opacity = 100\n");
    assert_eq!(said(&observe(&mut b, titled(1, "Inbox"), 0.0, 2)), vec![(1, 60)]);
    assert_eq!(said(&observe(&mut b, titled(1, "YouTube"), 0.0, 3000)), vec![(1, 100)]);
    assert_eq!(said(&observe(&mut b, titled(1, "Inbox"), 0.0, 6000)), vec![(1, 60)]);
}

#[test]
fn a_rule_cannot_lift_a_whole_monitor_window_below_100() {
    let mut b = with_rules("[[window-rule]]\nactive-opacity = 30\n");
    observe(&mut b, titled(1, "t"), 0.0, 2);
    b.focus(1, 10);
    assert_eq!(said(&b.press(Action::ToggleFullWidth, 20)), vec![(1, 100)]);
}

#[test]
fn a_reload_that_changes_only_a_rules_opacity_is_said_at_once() {
    let mut b = with_rules("[[window-rule]]\nmatch = { exe-ends-with = \"chrome.exe\" }\ninactive-opacity = 40\n");
    assert_eq!(said(&observe(&mut b, titled(1, "t"), 0.0, 2)), vec![(1, 40)]);
    let text = format!(
        "{NO_AIR}[window]\ninactive-opacity = 60\n[[window-rule]]\nmatch = {{ exe-ends-with = \"chrome.exe\" }}\ninactive-opacity = 25\n"
    );
    let out = b.feed(DomainEvent::Configured { config: Box::new(Config::parse(&text)), at_ms: 20 });
    assert_eq!(said(&out), vec![(1, 25)]);
}

#[test]
fn a_drag_says_nothing_about_opacity_the_shell_layers_drag_translucency_over_the_told_value() {
    // Story 23, model side: the drag level is a shell matter (`Hide`/`DragLevel`); the model
    // neither emits `Opacity` while the window is in hand nor forgets the value it told.
    let mut b = Bench::with("active-opacity = 60\n");
    b.born(1, 0.0, 1);
    assert_eq!(said(&b.focus(1, 10)), vec![(1, 60)]);
    let mut out = b.feed(DomainEvent::DragStarted { id: WindowId(1), at_ms: 100 });
    out.extend(observe(&mut b, attrs(1), 40.0, 120));
    out.extend(observe(&mut b, attrs(1), 80.0, 140));
    assert_eq!(said(&out), vec![]);
    // Dropped and settled: still 60, nothing to re-tell.
    assert_eq!(said(&b.focus(1, 900)), vec![]);
}

#[test]
fn the_whole_monitor_test_is_the_rings_own_visible_part_of_the_rectangle() {
    // A work area reaching past the monitor's bounds (the seam trims the window to the bounds):
    // the window covers the work area whole but its visible part does not, so the ring is drawn
    // and the window is not forced opaque.
    let mut b = Bench::with("active-opacity = 60\n");
    b.feed(DomainEvent::Topology {
        monitors: vec![
            MonitorDesc { id: MON, bounds: Rect::new(0.0, 0.0, 1000.0, 940.0), work_area: WORK, scale: 1.0, primary: true, key: None },
            MonitorDesc {
                id: MonitorId(2),
                bounds: Rect::new(1000.0, 0.0, 1000.0, 940.0),
                work_area: Rect::new(1000.0, 0.0, 1000.0, 900.0),
                scale: 1.0,
                primary: false,
                key: None,
            },
        ],
        desktop: Rect::new(0.0, 0.0, 2000.0, 940.0),
        at_ms: 5,
    });
    b.born(1, 0.0, 6);
    assert_eq!(said(&b.focus(1, 10)), vec![(1, 60)]);
    // Still 60 after the full-width toggle: nothing to say (it used to say 100).
    assert_eq!(said(&b.press(Action::ToggleFullWidth, 20)), vec![]);
}

#[test]
fn a_window_layered_by_its_own_design_takes_alpha_only_when_it_draws_through_directcomposition() {
    // An Electron app layers its own window at alpha 255 and draws through
    // DirectComposition: alpha works there, and 100 hands its own alpha back. A window that
    // paints itself (UpdateLayeredWindow, no DirectComposition) or keys a colour is left alone.
    use niriwin::shell::place::own_alpha;
    const LAYERED: i32 = 0x0008_0000;
    const NOREDIRECT: i32 = 0x0020_0000;
    const COLORKEY: u32 = 1;
    const ALPHA: u32 = 2;
    let dcomp = LAYERED | NOREDIRECT;
    assert_eq!(own_alpha(dcomp, Some((255, ALPHA))), Some(255), "the Electron case");
    assert_eq!(own_alpha(dcomp, Some((200, ALPHA))), Some(200), "its own alpha is what 100 restores");
    assert_eq!(own_alpha(dcomp, None), Some(255), "attributes unreadable (Electron, error 87): 255");
    assert_eq!(own_alpha(dcomp, Some((0, 0))), Some(255), "no alpha flag: fully opaque");
    assert_eq!(own_alpha(dcomp, Some((255, COLORKEY | ALPHA))), None, "a colour key would be lost");
    assert_eq!(own_alpha(LAYERED, Some((255, ALPHA))), None, "paints itself: not ours to touch");
    assert_eq!(own_alpha(NOREDIRECT, None), None, "not layered at all: the plain path");
}
