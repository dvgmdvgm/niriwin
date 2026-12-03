//! **A tap of Win opens the Frame shell's launcher** (ADR 0009, caelestia's Super): Win
//! pressed and released with nothing between - no other key, no mouse button (Win is
//! NiriWin's mouse modifier, so Win+drag is a gesture, not a tap) and not held long.
//! Pure: the hook feeds it what it sees and does what it answers.

/// A press held longer than this is not a tap (someone reading the chord sheet).
pub const TAP_MS: u64 = 600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WinTap {
    /// When Win went down, while the press can still be a tap.
    armed: Option<u64>,
    /// Whether either Win key is down.
    held: bool,
}

impl WinTap {
    pub const fn new() -> WinTap {
        WinTap { armed: None, held: false }
    }

    /// Win went down (either key; auto-repeat comes as more downs and changes nothing).
    pub fn win_down(&mut self, at_ms: u64, other_held: bool) {
        if !self.held {
            self.held = true;
            self.armed = (!other_held).then_some(at_ms);
        }
    }

    /// Any other key went down, or a mouse button: the press is a chord, not a tap.
    pub fn other(&mut self) {
        self.armed = None;
    }

    /// Win came up. `true` means it was a tap: open the launcher and mask the release so
    /// Start does not open.
    pub fn win_up(&mut self, at_ms: u64) -> bool {
        self.held = false;
        match self.armed.take() {
            Some(t) => at_ms.saturating_sub(t) <= TAP_MS,
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_quick_press_is_a_tap() {
        let mut t = WinTap::default();
        t.win_down(0, false);
        t.win_down(30, false);
        assert!(t.win_up(120));
    }

    #[test]
    fn a_chord_a_click_or_a_long_hold_is_not() {
        let mut t = WinTap::default();
        t.win_down(0, false);
        t.other();
        assert!(!t.win_up(50));
        t.win_down(100, false);
        assert!(!t.win_up(100 + TAP_MS + 1));
        t.win_down(1000, true);
        assert!(!t.win_up(1050), "Ctrl held first makes it Ctrl+Win");
        assert!(!t.win_up(1060), "a second release fires nothing");
    }
}
