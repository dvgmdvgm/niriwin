//! The default table speaks **Win**, the way niri's does with Super: Win to act,
//! Win+Shift to carry the column, Ctrl+Win to carry the window. Alt is left to the
//! applications - Back and Forward in browsers work again out of the box.

use niriwin::model::actions::Action;
use niriwin::model::input::{
    chord, vk_digit, Bindings, ALT, CTRL, SHIFT, VK_A, VK_F, VK_LEFT, VK_OEM_COMMA, VK_PRIOR,
    VK_RIGHT, VK_SPACE, VK_UP, VK_V, WIN,
};

const VK_OEM_PERIOD: u32 = 0xBE;

#[test]
fn the_default_table_is_the_win_scheme() {
    let b = Bindings::new();
    let at = |m, vk| b.action(chord(m, vk));
    assert_eq!(at(WIN, VK_LEFT), Some(Action::FocusColumnLeft));
    assert_eq!(at(WIN | SHIFT, VK_RIGHT), Some(Action::MoveColumnRight));
    assert_eq!(at(WIN, VK_UP), Some(Action::WorkspaceUp));
    assert_eq!(at(CTRL | WIN, VK_PRIOR), Some(Action::MoveWindowUp));
    assert_eq!(at(WIN, VK_A), Some(Action::ToggleOverview));
    assert_eq!(at(CTRL | WIN, VK_F), Some(Action::FullscreenWindow));
    assert_eq!(at(WIN, vk_digit(3)), Some(Action::FocusWorkspace(2)));
    assert_eq!(at(CTRL | WIN, vk_digit(0)), Some(Action::MoveWindowToWorkspace(9)));
    // niri's consume-or-expel: the comma sends the window left, the period right.
    assert_eq!(at(WIN, VK_OEM_COMMA), Some(Action::ConsumeOrExpelWindowLeft));
    assert_eq!(at(WIN, VK_OEM_PERIOD), Some(Action::ConsumeOrExpelWindowRight));
    assert_eq!(at(WIN | SHIFT, VK_OEM_PERIOD), Some(Action::ExpelWindowToRight));
    // Win+V is the shelf; the floating/tiling focus switch and the launcher ship unbound.
    assert_eq!(at(WIN, VK_V), Some(Action::ToggleShelfPanel));
    assert_eq!(at(WIN, VK_SPACE), None);
}

#[test]
fn alt_belongs_to_the_applications() {
    let b = Bindings::new();
    for (c, a) in b.rows() {
        assert_eq!(c.modifiers & ALT, 0, "{a:?} is bound with Alt by default");
    }
}
