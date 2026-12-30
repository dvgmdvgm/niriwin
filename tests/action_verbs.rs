//! **The twenty-one new verbs, at the seam**: chords in, placement intents out.
//!
//! The dictionary went from 26 verbs to 47 here, and with it came the first two
//! **requests to reality** the program has ever had. Four things are proved, and three
//! of them could not be proved before this ticket existed:
//!
//! * close and minimize are intents and *only* intents - the model does not change by
//!   one bit, which is what "a request to reality" means when it is written down;
//! * they are the only two verbs restricted to windows we manage, and the restriction
//!   is a property of the verb rather than of the row it is spelled on;
//! * the five index-taking verbs address what their number names, and **an index past
//!   the end of the list is a silent refusal that creates nothing** - ticket 31 built
//!   the mechanism and had no subject to demonstrate it on;
//! * the width preset cycle is read from config and always ends in full width.
//!
//! Nothing below reads a private field, sleeps, or touches Win32.

use std::collections::BTreeMap;

use niriwin::model::actions::{self, Action};
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{
    chord, vk_digit, Bindings, Gate, Verdict, ALT, WIN, CTRL, SHIFT, VK_C, VK_END, VK_HOME, VK_M, VK_NEXT,
    VK_OEM_COMMA, VK_OEM_PERIOD, VK_PRIOR, VK_Q, VK_R, VK_RIGHT, VK_T,
};
use niriwin::model::intents::PlacementIntent;
use niriwin::model::layout::Layout;
use niriwin::model::width::WidthPreset;

// ------------------------------------------------------------------------- the bench

const A: MonitorId = MonitorId(1);
const B: MonitorId = MonitorId(2);
/// Two 1200x800 screens side by side with a 40 px taskbar. Thirds and halves land on
/// whole numbers, so every assertion below can be exact.
const DESKTOP: Rect = Rect::new(0.0, 0.0, 2400.0, 800.0);
const THIRD: f64 = 400.0;
const HALF: f64 = 600.0;
const FULL: f64 = 1200.0;
/// Air off: this file is about what the verbs do, and the layout area has a file of its
/// own to be measured in.
const NO_AIR: &str = "[layout]\ngap = 0\nmargin = 0\n";
/// A chord no default row claims, for the verbs that ship without one.
const SPARE: u32 = 0x7C; // F13

fn monitor(id: MonitorId, x: f64) -> MonitorDesc {
    MonitorDesc {
        id,
        bounds: Rect::new(x, 0.0, 1200.0, 800.0),
        work_area: Rect::new(x, 0.0, 1200.0, 760.0),
        scale: 1.0,
        primary: id == A,
        key: None,
    }
}

fn attrs(id: u64) -> WindowAttrs {
    WindowAttrs {
        readable: true,
        is_window: true,
        style: WS_THICKFRAME | WS_CAPTION,
        visible: true,
        ..WindowAttrs::unreadable(WindowId(id))
    }
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Rect>,
    parked: BTreeMap<WindowId, bool>,
    /// Whose foreground the model last asked for. The one honest read of "who is
    /// focused" from outside: focus is published as an intent and nowhere else.
    focus: Option<u64>,
}

impl Bench {
    /// `n` plain windows on monitor A, born left to right, so the strip reads 1..=n.
    fn with(n: u64) -> Bench {
        Bench::configured(n, NO_AIR)
    }

    fn configured(n: u64, toml: &str) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            parked: BTreeMap::new(),
            focus: None,
        };
        assert!(
            b.layout.configure(&Config::parse(toml), &[]).is_empty(),
            "the bench's own file is understood"
        );
        b.feed(DomainEvent::Topology {
            monitors: vec![monitor(A, 0.0), monitor(B, 1200.0)],
            desktop: DESKTOP,
            at_ms: 0,
        });
        for i in 1..=n {
            b.born(i, A, i as f64 * 10.0);
        }
        b.activate(1, A);
        b
    }

    fn born(&mut self, id: u64, mon: MonitorId, x: f64) {
        let at = self.layout_x(mon) + x;
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(at, 100.0, 300.0, 300.0),
            minimized: false,
            monitor: mon,
            at_ms: id,
        });
    }

    fn layout_x(&self, mon: MonitorId) -> f64 {
        if mon == A {
            0.0
        } else {
            1200.0
        }
    }

    fn activate(&mut self, id: u64, mon: MonitorId) {
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: mon,
            has_owner: false,
            at_ms: 100,
        });
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        self.absorb(&out);
        out
    }

    fn absorb(&mut self, out: &[PlacementIntent]) {
        use niriwin::model::intents::Target;
        for i in out {
            match i {
                PlacementIntent::Batch(b) => {
                    for e in b.entries() {
                        match e.target {
                            Target::MoveAndSize(r) => {
                                self.placed.insert(e.id, r);
                                self.parked.insert(e.id, false);
                            }
                            Target::MoveOnly { .. } => {
                                self.parked.insert(e.id, true);
                            }
                        }
                    }
                }
                PlacementIntent::Focus { id } => self.focus = Some(id.0),
                _ => {}
            }
        }
    }

    fn press(&mut self, c: Chord) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Key {
            chord: c,
            at_ms: 1000,
        })
    }

    /// The verb by name, through the chord table the config just wrote. Used for the
    /// nine verbs that ship with no default spelling.
    fn spare(&mut self, key: &str) -> Vec<PlacementIntent> {
        let cfg = Config::parse(&format!(
            "{NO_AIR}[bindings]\n{key} = \"Ctrl+Alt+Shift+F13\"\n"
        ));
        assert!(
            self.layout.configure(&cfg, &[]).is_empty(),
            "{key} is a verb this version knows"
        );
        self.press(chord(CTRL | ALT | SHIFT, SPARE))
    }

    /// Where the window is on screen and how wide, or `None` while it is parked - a
    /// parked window is never given a size at all, by the DPI order rule.
    fn at(&self, id: u64) -> Option<(f64, f64)> {
        if self.parked.get(&WindowId(id)) == Some(&true) {
            return None;
        }
        self.placed.get(&WindowId(id)).map(|r| (r.x, r.w))
    }

    fn rect(&self, id: u64) -> Rect {
        *self.placed.get(&WindowId(id)).expect("window was placed")
    }

    /// The strip as the user sees it, left to right.
    fn on_screen(&self) -> Vec<u64> {
        let mut v: Vec<(f64, u64)> = self
            .placed
            .keys()
            .filter(|id| self.parked.get(id) != Some(&true))
            .map(|id| (self.placed[id].x, id.0))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        v.into_iter().map(|(_, id)| id).collect()
    }
}

/// **The shell-taskbar system verbs are the shell's, whole**: nameable and bindable, and the
/// model answers none of them - the intents stay empty and the strip stands where it was.
#[test]
fn volume_mute_and_brightness_verbs_are_nameable_and_the_model_answers_none() {
    for name in ["volume-up", "volume-down", "toggle-mute", "brightness-up", "brightness-down"] {
        assert_eq!(Action::from_name(name, None).map(|a| a.arity()), Some(0), "{name}");
        let mut b = Bench::with(3);
        let before = b.on_screen();
        assert!(b.spare(name).is_empty(), "{name} reached the model");
        assert_eq!(b.on_screen(), before, "{name} moved the strip");
    }
}

// -------------------------------------------------------------------- the dictionary

#[test]
fn twenty_one_new_verbs_bring_the_dictionary_to_forty_seven() {
    let names: Vec<&str> = actions::vocabulary().map(|(n, _)| n).collect();
    // Forty-seven when this ticket wrote them; ticket 34's pin and layer-focus verbs
    // brought the dictionary to forty-nine, and neither of them is asserted here.
    // KeyTips' `keytip-click` made it fifty; `toggle-shelf-panel` fifty-one; overview's
    // two zoom verbs fifty-three; the Frame shell's four drawers (ADR 0009) fifty-seven.
    // `fullscreen-window` (fullscreen-strip) made it fifty-eight.
    // The shell-taskbar system verbs (volume, mute, brightness) made it sixty-three.
    // niri's consume-or-expel pair made it sixty-nine.
    // `next-skin` (ADR 0019) made it seventy.
    assert_eq!(names.len(), 70);

    let nullary = [
        "move-window-up",
        "move-window-down",
        "focus-monitor-left",
        "focus-monitor-right",
        "consume-window-from-left",
        "expel-window-to-left",
        "center-column",
        "expand-column-to-available-width",
        "focus-column-first",
        "focus-column-last",
        "move-column-to-first",
        "move-column-to-last",
        "focus-workspace-previous",
        "reset-column-width",
        "close-window",
        "minimize-window",
    ];
    let indexed = [
        "focus-workspace",
        "focus-column",
        "focus-monitor",
        "move-window-to-workspace",
        "move-column-to-workspace",
    ];
    assert_eq!(nullary.len() + indexed.len(), 21);

    for name in nullary {
        assert_eq!(Action::from_name(name, None).map(|a| a.arity()), Some(0));
        assert_eq!(Action::from_name(name, Some(1)), None, "{name} takes nothing");
    }
    for name in indexed {
        assert_eq!(Action::from_name(name, Some(1)).map(|a| a.arity()), Some(1));
        assert_eq!(Action::from_name(name, None), None, "{name} takes an index");
    }

    // **All four membership verbs name their hand**, and the hand-less pair is gone:
    // `consume-window` and `expel-window` meant "from the right" without saying so, and
    // a user had to remember that instead of pressing the key they meant. They are
    // retired rather than aliased, which is what the config's append-only rule allows.
    assert!(names.contains(&"consume-window-from-right"));
    assert!(names.contains(&"expel-window-to-right"));
    assert!(!names.contains(&"consume-window"));
    assert!(!names.contains(&"expel-window"));

    // Deliberately not taken, and the reasons are in the ticket rather than here:
    // windowed-fullscreen toggling, input modes, or-combos and set-forms, names as
    // arguments, height verbs, and a bind-inhibit toggle.
    for absent in [
        "toggle-windowed-fullscreen",
        "enter-resize-mode",
        "set-column-width",
        "set-window-height",
        "toggle-binds-inhibit",
        "open-overview",
    ] {
        assert!(!names.contains(&absent), "{absent} was not taken");
    }
}

// ------------------------------------------------------------- requests to reality

#[test]
fn close_and_minimize_are_the_shells_and_the_model_answers_nothing() {
    // They address the window the person is looking at - the live foreground, which
    // only the shell can read (`shell::pump::request`) - so the chord is spent before it
    // reaches the model. Should one arrive anyway, nothing here moves: the window
    // leaves the layout when reality reports it gone, through the same door a click on
    // the title bar's cross uses, and until then the ring stands where it stood.
    let mut b = Bench::with(3);
    let before = b.placed.clone();

    assert!(b.press(chord(WIN | SHIFT, VK_Q)).is_empty());
    assert!(b.press(chord(WIN, VK_M)).is_empty());

    assert_eq!(b.placed, before, "not one window was asked to move");
    assert_eq!(b.on_screen(), vec![1, 2, 3], "and the strip still holds all three");
}

#[test]
fn every_verb_is_ours_whoever_holds_the_foreground() {
    // The two requests to reality used to be handed back over a window we do not
    // manage, which left `Alt+Shift+Q` closing nothing at all over a full-screen game -
    // and a game is neither a column nor a floater. They are ours over any foreground
    // now: over a stranger the shell performs the request on the live foreground itself
    // (`shell::pump::request`), and only a managed one reaches the model.
    let table = Bindings::new();
    // Every default row is Alt-based, so every one of them is swallowed, queued and
    // masked. `Gate::default()` is the ordinary desktop over a stranger: nothing
    // recording, no session, no inhibit.
    let ours = Verdict {
        swallow: true,
        queue: true,
        mask: true,
        record: false,
        ends_keytips: false,
    };
    for (c, action) in table.rows() {
        assert_eq!(table.lookup(c, Gate::default()), ours, "{action}");
    }

}

// ------------------------------------------------------------------- the index verbs

#[test]
fn an_index_past_the_ten_is_a_silent_refusal_that_creates_nothing() {
    let mut b = Bench::with(2);
    // Past the ten there is no chord at all - `Alt+0` is the tenth - so the only way to
    // name an index that is not there is to write it into config. It is still the silent
    // refusal it always was, and it still creates nothing.
    for key in [
        "\"focus-workspace 12\"",
        "\"move-column-to-workspace 12\"",
        "\"move-window-to-workspace 12\"",
        "\"focus-column 9\"",
        "\"focus-monitor 9\"",
    ] {
        assert!(b.spare(key).is_empty(), "{key} names nothing that is there");
    }
    assert_eq!(b.on_screen(), vec![1, 2], "and nothing moved");

    // **Nothing was created on the way.** A workspace born by number would be trimmed
    // off the tail on the same turn, so "the twelfth" would quietly become the eleventh
    // - a promise of a number that does not hold. The proof is that the eleventh is
    // still not there afterwards.
    assert!(
        b.spare("\"move-column-to-workspace 11\"").is_empty(),
        "workspace 11 was not conjured by the refusals above"
    );

    // And the guard is about range, not about numbers: the ninth slot is one of the ten,
    // so `Alt+9` - whose refusal this test used to assert - now lands.
    assert!(
        !b.press(chord(WIN, vk_digit(9))).is_empty(),
        "focus-workspace 9 names the ninth of ten"
    );
    assert_eq!(
        b.at(1),
        None,
        "the windows parked with the workspace they were on"
    );
    b.press(chord(WIN, vk_digit(1)));
    assert_eq!(b.on_screen(), vec![1, 2], "and came back when the viewport did");
}

#[test]
fn the_five_index_verbs_address_what_their_number_names() {
    let mut b = Bench::with(3);

    // `focus-column 3`: the third column of the strip, absolutely.
    b.spare("\"focus-column 3\"");
    assert_eq!(b.focus, Some(3));
    b.spare("\"focus-column 1\"");
    assert_eq!(b.focus, Some(1));

    // `focus-workspace 2`: the empty workspace below, which parks the whole strip.
    b.press(chord(WIN, vk_digit(2)));
    assert_eq!(b.at(1), None);
    b.press(chord(WIN, vk_digit(1)));
    assert_eq!(b.on_screen(), vec![1, 2, 3], "and back again");

    // `move-column-to-workspace 2`: the column travels and the viewport follows it.
    b.press(chord(WIN | SHIFT, vk_digit(2)));
    assert_eq!(b.on_screen(), vec![1], "alone on workspace 2");
    b.press(chord(WIN, vk_digit(1)));
    assert_eq!(b.on_screen(), vec![2, 3]);

    // `move-window-to-workspace 2` with the same payload as its stepping sibling.
    b.press(chord(CTRL | WIN, vk_digit(2)));
    assert_eq!(b.on_screen(), vec![1, 2], "window 2 joined window 1 there");
}

#[test]
fn focus_moves_between_monitors_carrying_nothing() {
    let mut b = Bench::with(1);
    b.born(2, B, 10.0);
    b.activate(1, A);
    let before = b.placed.clone();

    let out = b.spare("focus-monitor-right");
    assert_eq!(b.focus, Some(2));
    // The foreground moves and the focus ring follows it onto the other screen. Nothing
    // else does: no window is asked to go anywhere, which is the whole of "carrying
    // nothing".
    assert!(
        out.iter().all(|i| matches!(
            i,
            PlacementIntent::Focus { .. } | PlacementIntent::Overlay { .. } | PlacementIntent::Bar { .. }
        )),
        "the keyboard moved and not one window did: {out:?}"
    );
    assert_eq!(b.placed, before);

    b.spare("focus-monitor-left");
    assert_eq!(b.focus, Some(1));

    // By index, and monitors are ordered by where they sit - the index counts screens
    // from the left, not the order the OS enumerated them in.
    b.spare("\"focus-monitor 2\"");
    assert_eq!(b.focus, Some(2));
    assert!(
        b.spare("\"focus-monitor 3\"").is_empty(),
        "there is no third screen, and saying so is silent"
    );
    assert_eq!(b.focus, Some(2));
}

// ------------------------------------------------------------------ inside the column

#[test]
fn a_window_is_reordered_inside_its_column_without_leaving_it() {
    let mut b = Bench::with(2);
    // A column of two: window 2 steps right-to-left into window 1's column, focused.
    b.press(chord(WIN, VK_RIGHT));
    b.press(chord(WIN, VK_OEM_COMMA));
    assert_eq!(b.focus, Some(2));
    assert!(
        b.rect(1).y < b.rect(2).y,
        "window 1 is above window 2 to begin with"
    );

    b.press(chord(CTRL | WIN, VK_PRIOR));
    assert!(b.rect(2).y < b.rect(1).y, "and window 2 is above it now");
    assert_eq!(b.focus, Some(2), "the focus travelled with the window");
    assert_eq!(b.rect(1).x, b.rect(2).x, "still one column, at one x");
    assert_eq!(b.rect(1).w, b.rect(2).w);

    b.press(chord(CTRL | WIN, VK_NEXT));
    assert!(b.rect(1).y < b.rect(2).y, "and down again");

    // A no-op at the ends rather than a wrap, exactly as focus stops at the ends of the
    // strip: window 2 is at the bottom and cannot go further.
    assert!(b.press(chord(CTRL | WIN, VK_NEXT)).is_empty());
    assert!(b.rect(1).y < b.rect(2).y);
}

/// **niri's consume-or-expel on the comma and the period**: the window the user is on goes
/// into the neighbouring column on that side, focused; Shift expels it back out.
#[test]
fn the_comma_sends_the_window_left_the_period_right_and_shift_expels() {
    let mut b = Bench::with(3);
    b.press(chord(WIN, VK_END)); // focus the third column
    assert_eq!(b.focus, Some(3));

    // Sent left: window 3 joins column 2 at the bottom and keeps the focus.
    b.press(chord(WIN, VK_OEM_COMMA));
    assert_eq!(b.focus, Some(3), "the focus travels with the window");
    assert_eq!(b.at(1), Some((0.0, THIRD)));
    assert_eq!(b.rect(2).x, THIRD);
    assert_eq!(b.rect(3).x, THIRD, "one column now, where column 2 stood");
    assert!(b.rect(2).y < b.rect(3).y, "the sent window joins at the bottom");

    // Expelled to the right: back where it came from, still focused.
    b.press(chord(WIN | SHIFT, VK_OEM_PERIOD));
    assert_eq!(b.focus, Some(3));
    assert_eq!(b.on_screen(), vec![1, 2, 3]);
    assert_eq!(b.at(2), Some((THIRD, THIRD)));
    assert_eq!(b.at(3), Some((THIRD * 2.0, THIRD)));

    // And the period is the mirror: window 3 has no right neighbour, so nothing happens.
    assert!(b.press(chord(WIN, VK_OEM_PERIOD)).is_empty());
}

// ------------------------------------------------------------------- along the strip

#[test]
fn the_ends_of_the_strip_are_reachable_by_name() {
    let mut b = Bench::with(3);
    b.press(chord(WIN, VK_END));
    assert_eq!(b.focus, Some(3));
    b.press(chord(WIN, VK_HOME));
    assert_eq!(b.focus, Some(1));

    b.press(chord(WIN | SHIFT, VK_END));
    assert_eq!(b.on_screen(), vec![2, 3, 1], "the column went to the end");
    assert_eq!(b.focus, Some(1), "and focus stayed on what moved");

    b.press(chord(WIN | SHIFT, VK_HOME));
    assert_eq!(b.on_screen(), vec![1, 2, 3]);
    assert_eq!(b.focus, Some(1));

    // Already at the end is a no-op, not a wrap.
    assert!(b.press(chord(WIN | SHIFT, VK_HOME)).is_empty());
}

#[test]
fn centering_scrolls_the_viewport_and_changes_nothing_about_the_column() {
    let mut b = Bench::with(5);
    b.spare("\"focus-column 3\"");
    assert_eq!(b.focus, Some(3));

    b.press(chord(WIN, VK_C));
    // The third column sits at strip x 800 and is 400 wide, so the middle of a 1200
    // viewport puts its left edge at (1200 - 400) / 2.
    assert_eq!(b.at(3), Some(((FULL - THIRD) / 2.0, THIRD)));
    assert_eq!(b.at(2), Some((0.0, THIRD)), "its neighbours came with it");
    assert_eq!(b.at(4), Some((800.0, THIRD)));
}

#[test]
fn expanding_takes_the_width_the_viewport_is_not_already_showing() {
    let mut b = Bench::with(2);
    assert_eq!(b.at(1), Some((0.0, THIRD)));

    b.spare("expand-column-to-available-width");
    // One other column stands in the viewport, 400 wide; the remaining 800 is ours.
    assert_eq!(b.at(1), Some((0.0, FULL - THIRD)));
    assert_eq!(b.at(2), Some((FULL - THIRD, THIRD)));
}

#[test]
fn reset_gives_back_the_width_a_new_column_would_have_been_born_at() {
    let mut b = Bench::with(2);
    b.press(chord(WIN, VK_T));
    assert_eq!(b.at(1), Some((0.0, HALF)), "one rung up the cycle");

    b.press(chord(WIN | SHIFT, VK_R));
    assert_eq!(b.at(1), Some((0.0, THIRD)));

    // Reset means "what a new column here would get", so it follows `default-width`
    // rather than a constant of its own.
    let mut b = Bench::configured(2, &format!("{NO_AIR}[window]\ndefault-width = \"1/2\"\n"));
    b.press(chord(WIN, VK_T));
    b.press(chord(WIN | SHIFT, VK_R));
    assert_eq!(b.at(1), Some((0.0, HALF)));
}

// ------------------------------------------------------------------ the width cycle

#[test]
fn the_width_preset_cycle_is_read_from_config_and_always_ends_in_full_width() {
    // Ordered and subset: config picks which of the four named steps the cycle has and
    // in what order, and cannot invent a fifth.
    let cfg = Config::parse("[window]\nwidth-cycle = [\"1/3\", \"full\"]\n");
    assert!(cfg.diagnostics.is_empty());
    assert_eq!(cfg.width_cycle, vec![WidthPreset::OneThird, WidthPreset::Full]);

    // A cycle that does not end in full width is **repaired out loud**: the verb that
    // toggles full width would otherwise have nothing to address.
    let cfg = Config::parse("[window]\nwidth-cycle = [\"1/3\", \"1/2\"]\n");
    assert_eq!(
        cfg.width_cycle,
        vec![WidthPreset::OneThird, WidthPreset::Half, WidthPreset::Full]
    );
    assert_eq!(cfg.diagnostics.len(), 1, "{:?}", cfg.diagnostics);

    // Full width named in the middle is moved to the end rather than duplicated.
    let cfg = Config::parse("[window]\nwidth-cycle = [\"full\", \"1/2\"]\n");
    assert_eq!(cfg.width_cycle, vec![WidthPreset::Half, WidthPreset::Full]);

    // An entry that is not one of the four steps is stepped over and the rest stands.
    // A bare fraction is one of those: the cycle's vocabulary is words, not numbers.
    let cfg = Config::parse("[window]\nwidth-cycle = [\"1/3\", \"0.4\", \"full\"]\n");
    assert_eq!(cfg.width_cycle, vec![WidthPreset::OneThird, WidthPreset::Full]);
    assert_eq!(cfg.diagnostics.len(), 1);

    // And a list with nothing usable in it leaves the default cycle standing.
    let cfg = Config::parse("[window]\nwidth-cycle = [\"0.4\"]\n");
    assert_eq!(cfg.width_cycle.len(), 4);
}

#[test]
fn the_configured_cycle_is_the_one_the_width_verbs_walk() {
    let file = format!("{NO_AIR}[window]\nwidth-cycle = [\"1/3\", \"full\"]\n");
    let mut b = Bench::configured(2, &file);
    assert_eq!(b.at(1), Some((0.0, THIRD)));

    // Two rungs, so one step is full width and the next wraps to the bottom.
    b.press(chord(WIN, VK_T));
    assert_eq!(b.at(1), Some((0.0, FULL)));
    b.press(chord(WIN, VK_T));
    assert_eq!(b.at(1), Some((0.0, THIRD)));

    // Narrower walks the same two rungs the other way.
    b.press(chord(WIN | SHIFT, VK_T));
    assert_eq!(b.at(1), Some((0.0, FULL)));
}

// ---------------------------------------------------------------- the vertical axis

#[test]
fn focus_workspace_previous_goes_back_to_where_the_viewport_was() {
    let mut b = Bench::with(2);
    // Nothing has been looked away from yet, so there is nothing to go back to.
    assert!(b.spare("focus-workspace-previous").is_empty());

    b.press(chord(WIN, vk_digit(2)));
    assert_eq!(b.at(1), None, "the strip parked with its workspace");

    b.spare("focus-workspace-previous");
    assert_eq!(b.on_screen(), vec![1, 2], "and came back");

    // "Previous" is the one before this one, so saying it twice is a toggle.
    b.spare("focus-workspace-previous");
    assert_eq!(b.at(1), None);
}

#[test]
fn focusing_a_column_follows_the_center_focused_column_setting() {
    // Monitor A is 1200 wide. (setting, default width, windows, presses right, focused window, its x)
    let table = [
        ("never", "2/3", 3, 1, 2, 400.0),
        ("always", "2/3", 3, 1, 2, 200.0),
        ("on-overflow", "2/3", 3, 1, 2, 200.0),
        ("always", "1/3", 4, 3, 4, 400.0),
        ("on-overflow", "1/3", 4, 3, 4, 800.0),
    ];
    for (mode, width, n, presses, id, want) in table {
        let toml = format!("[layout]\ngap = 0\nmargin = 0\ncenter-focused-column = \"{mode}\"\n[window]\ndefault-width = \"{width}\"\n");
        let mut b = Bench::configured(n, &toml);
        for _ in 0..presses {
            b.press(chord(WIN, VK_RIGHT));
        }
        assert_eq!(b.focus, Some(id), "{mode} {width}");
        assert_eq!(b.rect(id).x, want, "{mode} {width}");
    }
}

#[test]
fn a_lone_column_narrowed_under_full_width_when_alone_is_centred_by_always() {
    // Monitor A is 1200 wide; the lone column fills it, then is narrowed to 2/3 = 800.
    let toml = "[layout]\ngap = 0\nmargin = 0\ncenter-focused-column = \"always\"\n[window]\nfull-width-when-alone = true\n";
    let mut b = Bench::configured(1, toml);
    assert_eq!(b.at(1), Some((0.0, 1200.0)));
    b.press(chord(WIN | SHIFT, VK_T));
    assert_eq!(b.at(1), Some((200.0, 800.0)), "centred, not left at the edge");
}

#[test]
fn a_lone_column_moved_onto_a_workspace_with_neighbours_shows_them_beside_it() {
    // Monitor A is 1200 wide, columns 1/3 = 400. Two columns go to workspace 2 first, so
    // the third is left alone at full width; carried over, it must not keep that width
    // for the scroll and end up pinned to the left with its neighbours off screen.
    let toml = "[layout]
gap = 0
margin = 0
center-focused-column = \"never\"
[window]
default-width = \"1/3\"
full-width-when-alone = true
[bindings]
move-column-to-workspace-down = \"Ctrl+Alt+Shift+F13\"
focus-workspace-previous = \"Ctrl+Alt+Shift+F14\"
";
    let mut b = Bench::configured(3, toml);
    let (carry, back) = (chord(CTRL | ALT | SHIFT, SPARE), chord(CTRL | ALT | SHIFT, SPARE + 1));
    for _ in 0..2 {
        b.press(carry);
        b.press(back);
    }
    let lone = b.focus.expect("a column is left on workspace 1");
    assert_eq!(b.on_screen(), vec![lone]);
    assert_eq!(b.at(lone), Some((0.0, 1200.0)), "alone, so full width");
    b.press(carry);
    assert_eq!(b.focus, Some(lone));
    assert_eq!(b.at(lone), Some((800.0, 400.0)), "at the right, the two before it on screen");
    assert_eq!(b.on_screen().len(), 3);
}

#[test]
fn center_column_centres_a_narrowed_lone_column_under_full_width_when_alone() {
    // Monitor A is 1200 wide; `never` leaves the narrowed lone column at the left edge,
    // and center-column is the user asking for it in the middle anyway.
    let toml = "[layout]\ngap = 0\nmargin = 0\ncenter-focused-column = \"never\"\n[window]\nfull-width-when-alone = true\n";
    let mut b = Bench::configured(1, toml);
    b.press(chord(WIN | SHIFT, VK_T));
    assert_eq!(b.at(1), Some((0.0, 800.0)));
    b.press(chord(WIN, VK_C));
    assert_eq!(b.at(1), Some((200.0, 800.0)), "centred, and the lone-column rule kept it there");
}
