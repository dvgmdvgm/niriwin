//! The layer icon's geometry on the canvas's 24 grid (`design-source/canvas/layer-icon`).

use niriwin::shell::widgets::preset::layer_shape;

#[test]
fn raised_is_the_card_on_top_at_its_rest_place() {
    let s = layer_shape(0.0);
    assert!(s.over);
    assert_eq!((s.card.x, s.card.y, s.card.w, s.card.h), (5.0, 10.0, 14.0, 11.0));
    assert_eq!(s.columns.map(|c| c.x), [2.0, 9.5, 17.0]);
}

#[test]
fn halfway_the_card_sits_wholly_below_the_columns_and_depth_flips() {
    let s = layer_shape(0.5);
    assert!(!s.over, "at 0.5 the card is under");
    assert!(s.card.y >= s.columns[0].y + s.columns[0].h, "clear of the columns");
    assert!((s.card.w - 14.0 * 0.55).abs() < 1e-4);
}

#[test]
fn sunken_is_the_card_back_at_rest_below_the_columns() {
    let (a, b) = (layer_shape(1.0), layer_shape(0.0));
    assert!(!a.over);
    assert!((a.card.y - b.card.y).abs() < 1e-3 && (a.card.w - b.card.w).abs() < 1e-3);
}

#[test]
fn progress_is_clamped_to_zero_one() {
    for (p, q) in [(-3.0, 0.0), (2.5, 1.0)] {
        let (a, b) = (layer_shape(p), layer_shape(q));
        assert_eq!((a.card, a.over), (b.card, b.over));
    }
}
