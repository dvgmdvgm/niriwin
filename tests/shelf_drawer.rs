//! **The shelf panel is a drawer** (unified-shell ticket 17): the model's "open the shelf" opens a
//! drawer at the shelf widget, on whichever edge it stands, drawn by the frame's painter; its
//! cards, columns, tabs, selection and clicks are the old panel's, found here by name.
//! The painting tests need a hardware Direct3D device, as the goldens do.


use niriwin::model::bar::{BarSnapshot, MediaBadge, OpensOn, PanelAnchor, PanelOpen, ShelfCard, ShelfGroup, ShelfPanel, ShelfView};
use niriwin::model::config::{Config, ShelfButton};
use niriwin::model::drawers::Kind;
use niriwin::model::events::{DomainEvent, OverlaySurface, PointerPhase, ShelfSpot};
use niriwin::model::frame::Box2;
use niriwin::model::ids::MonitorId;
use niriwin::model::intents::Motion;
use niriwin::model::shell_config::Side;
use niriwin::shell::frame::shelf_ui::{self, Ctl};
use niriwin::shell::frame::{self, Hit, Mon};
use niriwin::shell::{bar, gpu::Gpu, shelf_panel};

use crate::PROGRAM as ONE;

fn card(id: u64, group: ShelfGroup, name: &str, detail: &str) -> ShelfCard {
    ShelfCard { id, group, name: name.into(), detail: detail.into(), preview: String::new(), badge: MediaBadge::None, code: vec![], swatch: None }
}

fn view(monitor: MonitorId) -> ShelfPanel {
    ShelfPanel {
        monitor,
        why: PanelOpen::Click,
        anchor: PanelAnchor::Button,
        cards: vec![
            card(3, ShelfGroup::Text, "Tracking number", "41 chars"),
            card(2, ShelfGroup::Links, "niri-wm/niri", "github.com"),
            card(1, ShelfGroup::Media, "clip.mp4", "2 MB"),
        ],
        clipboard: vec![card(10, ShelfGroup::Text, "from the clipboard", "18 chars")],
        opens_on: OpensOn::All,
        new: None,
        selected: vec![],
    }
}

/// The panel opened afresh on a view.
fn up(v: ShelfPanel) {
    shelf_ui::set_work(1920.0, 1080.0);
    shelf_ui::set_view(None);
    shelf_ui::set_view(Some(v));
}

fn names() -> Vec<String> {
    shelf_ui::plan().items.into_iter().filter(|i| i.hit.is_some()).map(|i| i.name).collect()
}

fn heard() -> Vec<(PointerPhase, ShelfSpot)> {
    shelf_panel::pump(0)
        .into_iter()
        .filter_map(|e| match e {
            DomainEvent::Overlay { event, .. } => match event.surface {
                OverlaySurface::Shelf(s) => Some((event.phase, s)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn the_drawer_has_the_tabs_cards_and_controls_of_the_old_panel() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    up(view(MonitorId(1)));
    let have = names();
    for want in ["All 3", "Clipboard 1", "Tracking number", "Select Tracking number", "Insert niri-wm/niri", "Remove clip.mp4"] {
        assert!(have.iter().any(|h| h == want), "no control named {want:?} in {have:?}");
    }
    let texts = shelf_ui::plan().texts();
    for want in ["Text", "Links", "Media", "41 chars", "github.com"] {
        assert!(texts.iter().any(|t| t == want), "no text {want:?} in {texts:?}");
    }
    assert!(!have.iter().any(|h| h == "Clear"), "the selection bar waits for a selection");
}

#[test]
fn the_clipboard_tab_shows_the_history_and_an_emptied_one_falls_back_to_all() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    up(view(MonitorId(1)));
    shelf_ui::click(Ctl::Tab(1));
    let have = names();
    assert!(have.iter().any(|h| h == "from the clipboard") && !have.iter().any(|h| h == "Tracking number"), "{have:?}");
    let mut v = view(MonitorId(1));
    v.clipboard.clear();
    shelf_ui::set_view(Some(v));
    assert!(names().iter().any(|h| h == "Tracking number"), "back on All");
}

#[test]
fn an_empty_shelf_says_drop_here() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = view(MonitorId(1));
    v.cards.clear();
    up(v);
    assert!(shelf_ui::plan().texts().iter().any(|t| t == "Drop here"));
}

#[test]
fn a_checkbox_reports_the_whole_selection_and_the_bar_appears() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    up(view(MonitorId(1)));
    let _ = shelf_panel::pump(0);
    shelf_ui::click(Ctl::Check(3));
    shelf_ui::click(Ctl::Check(1));
    let said: Vec<Vec<u64>> = shelf_panel::pump(0)
        .into_iter()
        .filter_map(|e| if let DomainEvent::ShelfSelect { ids, .. } = e { Some(ids) } else { None })
        .collect();
    assert_eq!(said, vec![vec![3], vec![3, 1]]);
    let have = names();
    for want in ["Clear", "Invert", "Insert"] {
        assert!(have.iter().any(|h| h == want), "{want} in {have:?}");
    }
    assert!(shelf_ui::plan().texts().iter().any(|t| t == "2 selected"));
    shelf_ui::click(Ctl::Invert);
    assert_eq!(shelf_ui::selected(), vec![2]);
    shelf_ui::click(Ctl::Clear);
    assert!(shelf_ui::selected().is_empty());
}

#[test]
fn a_card_reports_its_press_its_moves_and_its_release_and_the_buttons_are_clicks() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    up(view(MonitorId(1)));
    let _ = heard();
    shelf_ui::press(Ctl::Card(2), 10.0, 10.0);
    shelf_ui::moved(Ctl::Card(2));
    shelf_ui::release(Ctl::Card(2), 40.0, 10.0);
    assert_eq!(
        heard(),
        vec![(PointerPhase::Down, ShelfSpot::Card(2)), (PointerPhase::Moved, ShelfSpot::Card(2)), (PointerPhase::Up, ShelfSpot::Card(2))]
    );
    shelf_ui::click(Ctl::Remove(2));
    assert_eq!(heard(), vec![(PointerPhase::Down, ShelfSpot::Remove(2)), (PointerPhase::Up, ShelfSpot::Remove(2))]);
    // The + is a click unless the press travelled: then it is the card being carried.
    shelf_ui::press(Ctl::Paste(3), 10.0, 10.0);
    shelf_ui::release(Ctl::Paste(3), 11.0, 10.0);
    assert_eq!(
        heard(),
        vec![(PointerPhase::Down, ShelfSpot::Card(3)), (PointerPhase::Down, ShelfSpot::Paste(3)), (PointerPhase::Up, ShelfSpot::Paste(3))]
    );
    shelf_ui::click(Ctl::Check(3));
    shelf_ui::click(Ctl::Insert);
    let h = heard();
    assert_eq!(&h[h.len() - 2..], &[(PointerPhase::Down, ShelfSpot::PasteSelected), (PointerPhase::Up, ShelfSpot::PasteSelected)]);
}

// ------------------------------------------------------------------------------ the frame

fn snapshot(monitor: MonitorId) -> BarSnapshot {
    BarSnapshot {
        monitor,
        pills: vec![],
        floats: vec![],
        sunken: false,
        tasks: Default::default(),
        zones: vec![],
        shelf: Some(ShelfView { at: ShelfButton::Right, count: 3 }),
        motion: Motion::Workspace { dy: 0.0 },
    }
}

fn gpu() -> Gpu {
    niriwin::shell::icon_font::resolve().expect("an icon font");
    niriwin::shell::widgets::preset::fix_clock("14:32");
    Gpu::create(&std::env::temp_dir()).expect("this test needs a hardware Direct3D device")
}

const W: i32 = 1600;
const H: i32 = 800;

fn bar_layout(gpu: &Gpu, monitor: MonitorId, open: bool) -> Vec<u8> {
    bar::configure(&Config::parse("[bar]\npreset = \"amber\"\n"));
    bar::show(snapshot(monitor));
    niriwin::shell::widgets::preset::fix_desk(None);
    {
        let mut st = frame::state();
        st.mons.clear();
        st.mons.push(Mon::offscreen(monitor, W, H, 1.0));
    }
    let mut v = view(monitor);
    v.anchor = PanelAnchor::Zone;
    up(v);
    if open {
        frame::shelf_view_at(Some((monitor, PanelAnchor::Zone)), 0.0);
    }
    let draw = |kit: &niriwin::shell::paint::Kit| frame::paint_offscreen(kit, monitor, 10_000.0);
    let _ = gpu.kit.offscreen(W as u32, H as u32, draw);
    gpu.kit.offscreen(W as u32, H as u32, draw).expect("a frame")
}

fn ink(px: &[u8], b: Box2) -> usize {
    let mut n = 0;
    for y in b.t as i32..b.b as i32 {
        for x in b.l as i32..b.r as i32 {
            if px[((y * W + x) * 4 + 3) as usize] > 0 {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn the_shelf_drawer_comes_out_of_the_bar_with_its_controls_as_hits_and_closes_with_the_model() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let monitor = MonitorId(2200);
    let rest = bar_layout(&gpu, monitor, false);
    let px = bar_layout(&gpu, monitor, true);
    if let Ok(dir) = std::env::var("NIRIWIN_DRAWER_SHOTS") {
        let file = std::path::Path::new(&dir).join("Shelf-top.png");
        niriwin::shell::picture::png_of_bgra(W as u32, H as u32, &px, &file).expect("a png");
    }
    assert_eq!(frame::widget_kind(), Some(Kind::Shelf));
    assert_eq!(frame::widget_monitor(), Some(monitor));
    let (hits, rect) = {
        let st = frame::state();
        let m = &st.mons[0];
        let (w, h) = shelf_ui::size();
        let r = m.widget.as_ref().map(|w| w.at).unwrap();
        assert!(r.w() >= w - 1.0 && r.h() >= h - 1.0, "{r:?} for {w}x{h}");
        (m.hits.iter().filter(|(_, h)| matches!(h, Hit::Shelf(c) if *c != Ctl::Header)).count(), r)
    };
    let body = Box2::new(rect.l + 4.0, rect.t + 4.0, rect.r - 4.0, rect.b - 4.0);
    assert!(ink(&px, body) as f32 > body.w() * body.h() * 0.9, "the drawer is not filled");
    assert_eq!(ink(&rest, body), 0, "nothing there at rest");
    // Two tabs and three cards; a card's checkbox, + and × take presses only while they show.
    assert_eq!(hits, 5, "controls are hits");
    // An outside press is the model's to close; the model's None takes it down.
    frame::shelf_view_at(None, 20_000.0);
    assert_eq!(frame::widget_kind(), None);
}

#[test]
fn on_a_vertical_edge_the_drawer_grows_out_of_the_widgets_edge() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let monitor = MonitorId(2201);
    bar_layout(&gpu, monitor, false);
    up(view(monitor));
    frame::open_shelf_at(monitor, 0, Side::Left, niriwin::model::bar_widgets::Zone::Center, (300.0, 300.0), 0.0);
    let _ = gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, monitor, 10_000.0));
    let st = frame::state();
    let m = &st.mons[0];
    assert_eq!(m.widget.as_ref().map(|w| (w.kind, w.side)), Some((Kind::Shelf, Side::Left)));
    assert!(m.drawers.get(Kind::Shelf).is_open());
}

// ------------------------------------------------------------------ behaviour kept from the panel

#[test]
fn columns_wider_than_the_drawer_scroll_sideways_and_the_last_one_becomes_reachable() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    up(view(MonitorId(1)));
    shelf_ui::set_work(700.0, 800.0);
    let media_head = |p: &shelf_ui::Plan| {
        p.items.iter().find(|i| matches!(&i.draw, shelf_ui::Draw::Head { name, .. } if name == "Media")).map(|i| i.b).unwrap()
    };
    let p = shelf_ui::plan();
    assert!(p.max_hscroll > 0.0, "the columns overflow");
    assert!(p.items.iter().any(|i| matches!(i.draw, shelf_ui::Draw::HBar { .. })), "a scroll bar says so");
    assert!(media_head(&p).r > p.w - 12.0, "the last column is out of sight at first");
    shelf_ui::scroll(-120 * 20, true, 0.0, 0.0);
    let p = shelf_ui::plan();
    let h = media_head(&p);
    assert!(h.r <= p.w - 12.0 + 0.5 && h.l >= 12.0, "{h:?} in {}", p.w);
    shelf_ui::scroll(120 * 20, true, 0.0, 0.0);
    assert!(media_head(&shelf_ui::plan()).r > p.w - 12.0, "and back");
    shelf_ui::set_work(1920.0, 1080.0);
}

#[test]
fn the_wheel_scrolls_only_the_column_under_it_and_stops_at_that_columns_end() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = view(MonitorId(1));
    // Work height 600 shows about four rows: both columns overflow, the text one further.
    v.cards = (0..20).map(|i| card(100 + i, ShelfGroup::Text, &format!("t{i}"), "")).collect();
    v.cards.extend((0..10).map(|i| card(200 + i, ShelfGroup::Links, &format!("l{i}"), "")));
    up(v);
    shelf_ui::set_work(1920.0, 600.0);
    let cards = |group: ShelfGroup| -> Vec<(String, Box2)> {
        let of = |i: shelf_ui::Item| matches!(&i.draw, shelf_ui::Draw::Card { card, .. } if card.group == group).then_some((i.name, i.b));
        shelf_ui::plan().items.into_iter().filter_map(of).collect()
    };
    let (text, links) = (cards(ShelfGroup::Text), cards(ShelfGroup::Links));
    let on = |b: Box2| (b.l + 30.0, b.t + 30.0);
    let ((tx, ty), (lx, ly)) = (on(text[0].1), on(links[0].1));
    shelf_ui::scroll(-120, false, lx, ly);
    assert_eq!(cards(ShelfGroup::Text), text, "the text stays");
    assert_eq!(cards(ShelfGroup::Links)[0].0, "l1", "a notch is one row");
    // Far past the end: the shorter column stops on its own last card, and turns back at once.
    shelf_ui::scroll(-120 * 50, false, lx, ly);
    let end = cards(ShelfGroup::Links);
    assert_eq!(end.last().unwrap().0, "l9");
    assert!(end.len() >= 4, "no empty space under the last card: {end:?}");
    shelf_ui::scroll(-120 * 2, false, tx, ty);
    assert_eq!(cards(ShelfGroup::Links), end, "the links stay");
    assert_eq!(cards(ShelfGroup::Text)[0].0, "t2");
    shelf_ui::scroll(-120, false, 0.0, 0.0);
    assert_eq!(cards(ShelfGroup::Links), end, "off the columns the wheel moves none");
    shelf_ui::set_work(1920.0, 1080.0);
}

#[test]
fn a_marquee_stays_in_the_column_it_began_in() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = view(MonitorId(1));
    v.cards = vec![
        card(5, ShelfGroup::Text, "t3", ""),
        card(4, ShelfGroup::Text, "t2", ""),
        card(3, ShelfGroup::Text, "t1", ""),
        card(2, ShelfGroup::Links, "link", ""),
    ];
    up(v);
    let p = shelf_ui::plan();
    let box_of = |name: &str| p.items.iter().find(|i| i.name == name && matches!(i.draw, shelf_ui::Draw::Card { .. })).map(|i| i.b).unwrap();
    let (link, text) = (box_of("link"), box_of("t3"));
    // Press on the links column's empty space under its card, drag up and left over everything.
    shelf_ui::lasso_start(link.l + 10.0, link.b + 20.0);
    shelf_ui::lasso_move(text.l + 5.0, link.t + 5.0);
    shelf_ui::lasso_end();
    assert_eq!(shelf_ui::selected(), vec![2]);
}

#[test]
fn tab_pills_are_as_wide_as_the_measurer_says_their_words_are() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_layout(&gpu, MonitorId(2202), true);
    let said = std::cell::Cell::new(0.0f32);
    let _ = gpu.kit.offscreen(8, 8, |kit| {
        use niriwin::shell::frame::gfx::{measure, Face, Font};
        said.set(measure(kit, "All 3", Font::new(Face::Sans, 12.0, 400)).0);
    });
    let hit = frame::state().mons[0].hits.iter().find(|(_, h)| *h == Hit::Shelf(Ctl::Tab(0))).map(|(b, _)| *b).unwrap();
    // 20 px of padding round the measured words, not a guess per character.
    assert!((hit.w() - 20.0 - said.get()).abs() < 0.5, "{} vs {}", hit.w(), said.get());
}

#[test]
fn the_shelf_widget_lights_while_its_drawer_is_out() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let monitor = MonitorId(2203);
    let closed = bar_layout(&gpu, monitor, false);
    assert_eq!(frame::widget_open_from(monitor), None);
    let open = bar_layout(&gpu, monitor, true);
    let index = bar::shelf_index();
    assert!(index.is_some());
    assert_eq!(frame::widget_open_from(monitor), index, "the shelf's widget is the one that is open");
    let band = |px: &[u8]| px[..(W * 30 * 4) as usize].to_vec();
    assert_ne!(band(&closed), band(&open), "the bar draws the open state");
}
