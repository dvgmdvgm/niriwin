//! **Widget slots on every edge** (unified-shell ticket 06): the layout function places each
//! widget on the edge it names, in its zone, in its form for the edge's orientation, over a fake
//! text measurer. Plus the width ladder, which moved here from the shell.

use niriwin::model::bar::pill as fold_pill;
use niriwin::model::bar_widgets::{Kind, Widget, Zone};
use niriwin::model::config::Config;
use niriwin::model::ids::WindowId;
use niriwin::model::shell_config::Side::{self, Bottom, Left, Right, Top};
use niriwin::model::shell_layout::{layout, Monitor};
use niriwin::model::shell_slots::{
    place_row, shown_columns, slots, vertical_form, words_fit, Extent, Form, Item, Natural, Placed, Row, Slot, TextMeasurer,
    WhichMonitor,
};

/// Ten per character, a line of 20, an icon of 16, an air of 4, a pad of 8.
struct Fake;
impl TextMeasurer for Fake {
    fn width(&self, text: &str) -> f32 {
        text.chars().count() as f32 * 10.0
    }
    fn line(&self) -> f32 {
        20.0
    }
    fn icon(&self) -> f32 {
        16.0
    }
    fn air(&self) -> f32 {
        4.0
    }
    fn pad(&self) -> f32 {
        8.0
    }
}

const MON: WhichMonitor<'static> = WhichMonitor { key: "A", device: "DISPLAY1", primary: true };

fn content(w: &Widget, _vertical: bool) -> Option<Natural> {
    Some(match w.kind {
        Kind::Clock => Natural::Text { line: "14:05".into(), stack: vec!["14".into(), "05".into()] },
        Kind::FocusedTitle => Natural::Text { line: "notes".into(), stack: vec![] },
        Kind::Media => Natural::Text { line: "Artist - Song".into(), stack: vec![] },
        _ => Natural::Icon,
    })
}

fn run(toml: &str) -> Vec<Slot> {
    let s = Config::parse(toml).shell_settings();
    let l = layout(&s, &Monitor::new(2000.0, 1000.0, 1.0));
    slots(&s, &l, &Fake, MON, &content)
}

fn on(v: &[Slot], side: Side, kind: Kind) -> &Slot {
    v.iter().find(|s| s.side == side && s.kind == kind).unwrap_or_else(|| panic!("no {kind:?} on {side:?}"))
}

const ALL_EDGES: &str = "[shell]\nkind = \"custom\"\n\
[shell.top]\nstate = \"band\"\nthickness = 40\nwidgets = [ { kind = \"clock\", zone = \"left\" }, { kind = \"clock\", zone = \"center\" }, { kind = \"clock\", zone = \"right\" } ]\n\
[shell.bottom]\nstate = \"band\"\nthickness = 40\nwidgets = [ { kind = \"clock\", zone = \"left\" } ]\n\
[shell.left]\nstate = \"band\"\nthickness = 60\nwidgets = [ { kind = \"clock\", zone = \"left\" }, { kind = \"clock\", zone = \"center\" }, { kind = \"clock\", zone = \"right\" } ]\n\
[shell.right]\nstate = \"band\"\nthickness = 60\nwidgets = [ { kind = \"clock\", zone = \"right\" } ]\n";

#[test]
fn every_edge_gets_its_widgets_in_its_zones() {
    let v = run(ALL_EDGES);
    assert_eq!(v.len(), 8);
    let tops: Vec<_> = v.iter().filter(|s| s.side == Top).collect();
    assert_eq!(tops.len(), 3);
    for s in &tops {
        assert_eq!((s.at.t, s.at.b), (0.0, 40.0), "a horizontal slot spans the band");
        assert_eq!(s.at.r - s.at.l, 50.0, "the clock's text, 5 chars");
    }
    assert_eq!(tops[0].at.l, 8.0, "start zone: after the pad");
    assert_eq!(tops[1].at.l, (2000.0 - 50.0) / 2.0, "centre zone is centred");
    assert_eq!(tops[2].at.r, 2000.0 - 8.0, "end zone: before the pad");
    let b = on(&v, Bottom, Kind::Clock);
    assert_eq!((b.at.t, b.at.b), (960.0, 1000.0));
    // Left runs along y between the top and bottom bands (40..960); its cross is the band's width.
    let lefts: Vec<_> = v.iter().filter(|s| s.side == Left).collect();
    assert_eq!(lefts.len(), 3);
    for s in &lefts {
        assert_eq!((s.at.l, s.at.r), (0.0, 60.0), "a vertical slot spans the band");
    }
    assert_eq!(lefts[0].at.t, 40.0 + 8.0);
    assert_eq!(lefts[1].at.t, 40.0 + (920.0 - 44.0) / 2.0);
    assert_eq!(lefts[2].at.b, 960.0 - 8.0);
    let r = on(&v, Right, Kind::Clock);
    assert_eq!((r.at.l, r.at.r), (1940.0, 2000.0));
    assert_eq!(r.at.b, 960.0 - 8.0);
}

#[test]
fn each_kind_has_its_vertical_form() {
    assert_eq!(vertical_form(Kind::Clock), Form::Stacked);
    assert_eq!(vertical_form(Kind::Workspaces), Form::Stacked);
    assert_eq!(vertical_form(Kind::FocusedTitle), Form::Upward);
    for k in [Kind::Media, Kind::Sysmon, Kind::Keyboard] {
        assert_eq!(vertical_form(k), Form::IconOnly, "{k:?}");
    }
}

#[test]
fn vertical_forms_take_their_length_along_the_edge() {
    let v = run(
        "[shell]\nkind = \"custom\"\n[shell.left]\nstate = \"band\"\nthickness = 60\n\
         widgets = [ { kind = \"clock\", zone = \"left\" }, { kind = \"title\", zone = \"left\" }, { kind = \"media\", zone = \"left\" } ]\n",
    );
    let len = |k| {
        let s = on(&v, Left, k);
        (s.form, s.at.b - s.at.t)
    };
    // Hours over minutes: two lines and the air between.
    assert_eq!(len(Kind::Clock), (Form::Stacked, 2.0 * 20.0 + 4.0));
    // Written upward: the text's own width.
    assert_eq!(len(Kind::FocusedTitle), (Form::Upward, 50.0));
    // Icon only, however long the text.
    assert_eq!(len(Kind::Media), (Form::IconOnly, 16.0));
}

#[test]
fn horizontal_forms_are_todays() {
    let v = run(
        "[shell]\nkind = \"custom\"\n[shell.top]\nstate = \"band\"\nthickness = 40\n\
         widgets = [ { kind = \"media\", zone = \"left\" } ]\n",
    );
    let m = on(&v, Top, Kind::Media);
    assert_eq!((m.form, m.at.r - m.at.l), (Form::Inline, 130.0));
}

#[test]
fn a_widget_filtered_to_other_monitors_gets_no_slot() {
    let v = run(
        "[shell]\nkind = \"custom\"\n[shell.top]\nstate = \"band\"\nthickness = 40\n\
         widgets = [ { kind = \"clock\", zone = \"left\", monitors = \"Z\" }, { kind = \"media\", zone = \"left\", monitors = \"primary\" } ]\n",
    );
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].kind, Kind::Media);
}

#[test]
fn rim_edges_have_no_slots_and_a_widget_without_content_none() {
    let toml = "[shell]\nkind = \"frame\"\n[shell.top]\nwidgets = [ { kind = \"clock\", zone = \"left\" } ]\n\
                [shell.right]\nwidgets = [ { kind = \"clock\", zone = \"left\" } ]\n";
    let v = run(toml);
    assert!(v.iter().all(|s| s.side != Right && s.side != Bottom));
    let s = Config::parse(toml).shell_settings();
    let l = layout(&s, &Monitor::new(2000.0, 1000.0, 1.0));
    let none = |_: &Widget, _: bool| None;
    assert!(slots(&s, &l, &Fake, MON, &none).is_empty());
}

#[test]
fn the_left_bars_items_are_widget_kinds() {
    for w in ["logo", "title", "tray", "status", "power", "workspaces", "clock"] {
        assert!(Kind::parse(w).is_some(), "{w}");
    }
}

// ---- the width ladder, as it was in the shell -------------------------------------------

fn columns(n: usize) -> Vec<(WindowId, Vec<Option<String>>)> {
    (0..n).map(|i| (WindowId(i as u64), vec![Some("a.exe".into())])).collect()
}

#[test]
fn the_ladder_is_four_steps_and_the_active_pill_never_shrinks() {
    let cols = columns(8);
    let inactive = fold_pill("2".into(), false, &cols);
    assert_eq!(inactive.columns.len(), 5);
    assert_eq!(shown_columns(&inactive, 0), 5, "step 0 is no shrink at all");
    assert_eq!(shown_columns(&inactive, 1), 3);
    assert_eq!(shown_columns(&inactive, 2), 1);
    assert_eq!(shown_columns(&inactive, 3), 0, "step 3 is the bare number");
    let active = fold_pill("1".into(), true, &cols);
    assert_eq!(active.columns.len(), 8);
    for step in 0..=3 {
        assert_eq!(shown_columns(&active, step), 8, "step {step}");
    }
}

#[test]
fn a_pill_shorter_than_a_step_is_left_alone() {
    let short = fold_pill("3".into(), false, &columns(2));
    assert_eq!(shown_columns(&short, 0), 2);
    assert_eq!(shown_columns(&short, 1), 2);
    assert_eq!(shown_columns(&short, 2), 1);
    assert_eq!(shown_columns(&short, 3), 0);
}

#[test]
fn middle_zones_drop_their_words_together_when_they_do_not_fit() {
    assert!(words_fit(&[100, 80, 60], 10, 280));
    assert!(words_fit(&[100, 80, 60], 10, 260));
    assert!(!words_fit(&[100, 80, 60], 10, 259));
    assert!(words_fit(&[], 10, 0));
}

fn gap(_: Kind, _: Kind) -> f32 {
    5.0
}

fn row(end: f32) -> Row<'static> {
    Row { origin: 0.0, start: 0.0, end, total: end, zone_gap: 10.0, trail: 2.0, gap: &gap }
}

const PILLS: Extent = Extent::Pills([200.0, 150.0, 100.0, 60.0]);

fn pills_and_a_clock(end: f32) -> Placed {
    let items = [
        Item { zone: Zone::Left, kind: Kind::Workspaces, extent: PILLS },
        Item { zone: Zone::Right, kind: Kind::Clock, extent: Extent::Fixed(50.0) },
    ];
    place_row(&row(end), &items)
}

#[test]
fn the_ladder_walks_down_until_it_fits_and_bare_pills_are_the_floor() {
    // 200 + trail 2 + zone gap 10 + 50 = 262
    assert_eq!(pills_and_a_clock(262.0).step, 0);
    assert_eq!(pills_and_a_clock(261.0).step, 1);
    assert_eq!(pills_and_a_clock(160.0).step, 3);
    // Nothing fits: still the floor, and the pills are laid at it.
    let p = pills_and_a_clock(10.0);
    assert_eq!((p.step, p.extent[0]), (3, 60.0));
}

#[test]
fn the_floats_are_cut_from_the_front_before_a_pill_shrinks_past_the_floor() {
    let items = [
        Item { zone: Zone::Left, kind: Kind::Workspaces, extent: PILLS },
        Item { zone: Zone::Left, kind: Kind::Floats, extent: Extent::Floats { n: 4, icon: 10.0, air: 2.0 } },
    ];
    // Pills at the floor (60) + gap 5 leaves 33 for the floats: two of them (22), not three (34).
    let p = place_row(&row(98.0), &items);
    assert_eq!((p.floats, p.step), (2, 3));
    assert_eq!(p.extent[1], 22.0);
}

#[test]
fn a_centre_zone_stays_centred_and_pushes_the_ladder() {
    let items = [
        Item { zone: Zone::Left, kind: Kind::Workspaces, extent: PILLS },
        Item { zone: Zone::Center, kind: Kind::Clock, extent: Extent::Fixed(100.0) },
    ];
    // The centre, 100 wide in 400, starts at 150; the pills + trail + zone gap must end by it.
    let p = place_row(&row(400.0), &items);
    assert_eq!(p.step, 2);
    assert_eq!(p.pos[1], 150.0);
}

#[test]
fn a_tray_and_the_floats_each_keep_their_own_icon_count() {
    let items = [
        Item { zone: Zone::Left, kind: Kind::Tray, extent: Extent::Floats { n: 3, icon: 10.0, air: 2.0 } },
        Item { zone: Zone::Left, kind: Kind::Floats, extent: Extent::Floats { n: 4, icon: 10.0, air: 2.0 } },
    ];
    let p = place_row(&row(500.0), &items);
    assert_eq!(p.extent, [34.0, 46.0]);
    assert_eq!(p.counts, [3, 4]);
    // Short on room each is cut on its own count, never past what it has.
    let p = place_row(&row(60.0), &items);
    assert!(p.counts[0] <= 3 && p.counts[1] <= 4 && p.counts.iter().sum::<usize>() < 7);
}

#[test]
fn a_point_finds_the_slot_it_is_in_on_any_edge() {
    use niriwin::model::shell_slots::slot_at;
    let v = run(ALL_EDGES);
    for s in &v {
        let (x, y) = ((s.at.l + s.at.r) / 2.0, (s.at.t + s.at.b) / 2.0);
        let hit = slot_at(&v, x, y).unwrap_or_else(|| panic!("nothing at {x},{y}"));
        assert_eq!((hit.side, hit.index), (s.side, s.index));
    }
    assert!(slot_at(&v, 1000.0, 500.0).is_none(), "the hole holds no slot");
}

// ---- a crowded zone collapses into "+N" (one-shell ticket 06) ---------------------------

const SIX_CLOCKS: &str = "widgets = [ { kind = \"clock\", zone = \"left\" }, { kind = \"clock\", zone = \"left\" }, { kind = \"clock\", zone = \"left\" }, \
{ kind = \"clock\", zone = \"left\" }, { kind = \"clock\", zone = \"left\" }, { kind = \"clock\", zone = \"left\" } ]\n";

fn crowded(edge: &str, thickness: u32) -> Vec<Slot> {
    let s = Config::parse(&format!("[shell]\nkind = \"custom\"\n[shell.{edge}]\nstate = \"band\"\nthickness = {thickness}\n{SIX_CLOCKS}")).shell_settings();
    let l = layout(&s, &Monitor::new(300.0, 300.0, 1.0));
    slots(&s, &l, &Fake, MON, &content)
}

fn assert_plus_two(v: &[Slot], side: Side, span: fn(&Slot) -> (f32, f32)) {
    assert_eq!(v.len(), 5, "four widgets and the pill");
    let (pill, shown) = v.split_last().unwrap();
    assert_eq!(pill.more, vec![4, 5], "the last two widgets of the zone wait behind it");
    assert!(shown.iter().all(|s| s.more.is_empty() && s.index < 4));
    assert_eq!((pill.side, pill.zone, pill.index), (side, Zone::Left, 4), "an ordinary slot of the zone, named by its first hidden widget");
    assert_eq!(pill.open, niriwin::model::bar_widgets::Open::Click, "the pill opens on a click");
    // Nothing overlaps and everything is inside the edge's span (a pad of 8 at each end of 300).
    let mut end = 8.0;
    for s in v {
        let (a, b) = span(s);
        assert!(a >= end && b <= 292.0, "{a}..{b} after {end}");
        end = b;
    }
}

#[test]
fn a_crowded_horizontal_zone_ends_in_a_plus_n_slot() {
    assert_plus_two(&crowded("top", 40), Top, |s| (s.at.l, s.at.r));
}

#[test]
fn a_crowded_vertical_zone_ends_in_a_plus_n_slot() {
    assert_plus_two(&crowded("left", 60), Left, |s| (s.at.t, s.at.b));
}

#[test]
fn a_zone_that_fits_has_no_plus_n_slot() {
    let v = run(ALL_EDGES);
    assert!(v.iter().all(|s| s.more.is_empty()));
}
