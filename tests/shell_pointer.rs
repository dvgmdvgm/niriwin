//! **One pointer resolution** (one-shell ticket 03): a point over each slot on each of the four
//! edges resolves to that slot with its edge and zone; an open drawer and a part win over what
//! they stand on.

use niriwin::model::frame::Box2;
use niriwin::model::shell_pointer::{resolve, Part, Under};

use niriwin::model::bar_widgets::{Kind, Zone};
use niriwin::model::shell_config::{Side, SIDES};
use niriwin::model::shell_slots::{Form, Slot};

fn slot(side: Side, zone: Zone, index: usize, at: Box2) -> Slot {
    Slot { index, kind: Kind::Clock, side, zone, form: Form::Inline, at, step: 0, floats: 0, open: niriwin::model::bar_widgets::Open::Click, more: vec![] }
}

#[test]
fn a_point_over_each_slot_on_each_edge_resolves_to_it() {
    let boxes = [
        (Side::Top, Box2::new(100.0, 0.0, 200.0, 30.0)),
        (Side::Left, Box2::new(0.0, 100.0, 30.0, 200.0)),
        (Side::Right, Box2::new(970.0, 100.0, 1000.0, 200.0)),
        (Side::Bottom, Box2::new(100.0, 570.0, 200.0, 600.0)),
    ];
    let slots: Vec<Slot> = boxes.iter().enumerate().map(|(i, (s, b))| slot(*s, [Zone::Left, Zone::Center, Zone::Right][i % 3], i, *b)).collect();
    assert_eq!(SIDES.len(), slots.len());
    for (n, s) in slots.iter().enumerate() {
        let got = resolve::<()>(&slots, &[], &[], (s.at.l + s.at.r) / 2.0, (s.at.t + s.at.b) / 2.0);
        let Under::Slot(i) = got else { panic!("{got:?}") };
        assert_eq!((i, slots[i].side, slots[i].zone), (n, s.side, s.zone));
    }
    assert_eq!(resolve::<()>(&slots, &[], &[], 500.0, 300.0), Under::Empty);
}

#[test]
fn an_open_drawer_wins_over_the_band_and_a_part_over_its_slot() {
    let band = slot(Side::Left, Zone::Left, 0, Box2::new(0.0, 0.0, 60.0, 300.0));
    let pill = Part { slot: Some(0), at: Box2::new(10.0, 10.0, 50.0, 50.0), id: 7u32 };
    let later = Part { slot: Some(0), at: Box2::new(20.0, 20.0, 40.0, 40.0), id: 8u32 };
    let drawer = Box2::new(40.0, 100.0, 300.0, 200.0);
    let slots = [band];
    assert_eq!(resolve(&slots, &[pill, later], &[drawer], 30.0, 30.0), Under::Part { slot: Some(0), id: 8 });
    assert_eq!(resolve(&slots, &[pill, later], &[drawer], 15.0, 15.0), Under::Part { slot: Some(0), id: 7 });
    assert_eq!(resolve(&slots, &[pill, later], &[drawer], 55.0, 150.0), Under::Drawer(0));
    assert_eq!(resolve(&slots, &[pill, later], &[drawer], 55.0, 250.0), Under::Slot(0));
}

mod panels {
    use super::*;
    use niriwin::model::bar_widgets::Open;
    use niriwin::model::shell_pointer::{panel_move, Out, PanelMove};

    fn slots(open: Open) -> Vec<Slot> {
        vec![Slot { open, ..slot(Side::Right, Zone::Center, 3, Box2::new(970.0, 100.0, 1000.0, 200.0)) }]
    }

    #[test]
    fn hover_opens_a_hover_panel_and_leaving_widget_and_drawer_closes_it() {
        let s = slots(Open::Hover);
        assert_eq!(panel_move::<()>(&s, &Under::Slot(0), None), PanelMove::Open(0));
        let out = Some(Out { side: Side::Right, index: 3, by_hover: true });
        assert_eq!(panel_move::<()>(&s, &Under::Slot(0), out), PanelMove::Keep, "already out");
        assert_eq!(panel_move::<()>(&s, &Under::Drawer(0), out), PanelMove::Keep, "on the drawer");
        assert_eq!(panel_move::<()>(&s, &Under::Empty, out), PanelMove::Close, "on neither");
    }

    #[test]
    fn a_click_panel_ignores_hover_and_a_clicked_panel_stays() {
        let s = slots(Open::Click);
        assert_eq!(panel_move::<()>(&s, &Under::Slot(0), None), PanelMove::Keep);
        let clicked = Some(Out { side: Side::Right, index: 3, by_hover: false });
        assert_eq!(panel_move::<()>(&s, &Under::Empty, clicked), PanelMove::Keep);
        let hovered = Some(Out { side: Side::Left, index: 0, by_hover: true });
        assert_eq!(panel_move::<()>(&s, &Under::Slot(0), hovered), PanelMove::Close, "onto a click widget");
    }
}
