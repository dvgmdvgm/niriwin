//! A Win or Alt release is masked when the hand used it for something since it went
//! down: the chord sheet showed, or a mouse gesture took the modifier (Win+drag, Win+resize).
//! Masking at the press alone was not enough: Start still opened on the release after a
//! Win+drag that went through the system move loop.

use niriwin::model::input::{release_needs_mask, VK_LWIN, VK_RWIN};

const VK_MENU: u32 = 0x12;
const VK_SHIFT: u32 = 0x10;

#[test]
fn a_win_release_after_a_mouse_gesture_is_masked() {
    assert!(release_needs_mask(VK_LWIN, false, true));
    assert!(release_needs_mask(VK_RWIN, false, true));
}

#[test]
fn an_alt_release_after_a_mouse_gesture_is_masked() {
    assert!(release_needs_mask(VK_MENU, false, true));
}

#[test]
fn the_chord_sheet_still_masks_its_release() {
    assert!(release_needs_mask(VK_LWIN, true, false));
}

#[test]
fn a_bare_win_tap_is_left_to_windows() {
    // Nothing happened while Win was down: the release is the user's Start menu.
    assert!(!release_needs_mask(VK_LWIN, false, false));
}

#[test]
fn shift_never_needs_a_mask() {
    assert!(!release_needs_mask(VK_SHIFT, true, true));
}
