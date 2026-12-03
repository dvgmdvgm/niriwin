//! Tabbed columns: **a display mode over the same column, not a second column type**.
//!
//! Settled by CONTEXT.md ("Display mode") and issue `20-column-vertical-overflow.md`.
//! A tabbed column holds exactly the windows it held a moment ago, in the same order,
//! with the same focus - only one of them is on the desktop. That is the whole of the
//! feature, and the reason it is three small functions rather than a structure:
//!
//! * **The mode changes nothing about membership.** Consume, expel, focus up/down,
//!   widths and every workspace verb read a tabbed column exactly as they read any
//!   other. The count is read in exactly one place, [`stacked`], and it decides only
//!   whether there is a *picture* to draw - never what the column is or what it holds.
//! * **The visible tab is the column's own focused window.** There is no second focus
//!   to keep in step, which is why switching tabs *is* [`Action::FocusWindowUp`] /
//!   [`Action::FocusWindowDown`] and needs no verb of its own - the same pair niri
//!   switches tabs with. Focus following the visible tab is then not a rule to enforce
//!   but the same fact said once.
//! * **The program never flips the mode.** Not on overflow, not on a window count, not
//!   on a monitor of another height - [`toggle`] has exactly one caller and it is the
//!   user's verb. A mode the program flipped by itself would flip back on the next
//!   monitor, and the display mode is something the user *sees*.
//!
//! Every tab is laid out at the column's **own rectangle**, one on top of another, and
//! the non-visible ones are then parked by the **third presence reason** - which is
//! exactly the arrangement `presence.rs` describes: "a hidden tab is stacked under the
//! visible one where a rectangle test would call it present". Parking in v0 is always
//! dead: the tab stays a real `HWND`, alive to every API and clickable in the taskbar,
//! showing its last frame (issue `16` measured warm-up out, and a non-visible tab
//! showing a stale picture is accepted).

use crate::model::height::{distribute, HeightInput, HeightPlan};
use crate::model::column::Column;

/// **Where the tab strip's slots divide, and the one place that arithmetic lives.**
/// `n + 1` boundaries across a strip `w` wide, measured from its left edge: slot `i` is
/// `[edge(i), edge(i + 1))`, equal but for the rounding, which the last one takes.
///
/// Two callers, one on each side of the seam - the shell draws the icons in these slots
/// and the model resolves a click into an index - and they must not be two divisions.
/// Integer arithmetic on one side and floating point on the other is exactly how the tab
/// under the finger and the tab that takes the focus come to disagree at an edge.
pub fn slot_edge(w: f64, n: usize, i: usize) -> f64 {
    if n == 0 {
        return 0.0;
    }
    (i.min(n) as f64 * w / n as f64).floor()
}

/// Which slot a point `dx` from the strip's left edge is in, clamped to the strip. The
/// inverse of [`slot_edge`], and the resolver both a click and a hit test go through.
pub fn slot_at(w: f64, n: usize, dx: f64) -> usize {
    if n == 0 || w <= 0.0 {
        return 0;
    }
    // Walking the edges rather than dividing again: a second division is a second
    // rounding, and the two would part company on the pixel either side of a boundary.
    (1..n).take_while(|i| dx >= slot_edge(w, n, *i)).count()
}

/// The user's verb, and the **only** way the display mode ever changes.
pub(crate) fn toggle(col: &mut Column) {
    col.tabbed = !col.tabbed;
}

/// **Is this column drawn as a stack?** Tabbed, and holding more than one window.
///
/// The one count the model reads, and it is not a second mode: `tabbed` stays exactly
/// where the user left it, so a column left alone by an expel shows no strip and finds
/// itself tabbed again the moment a window is consumed back into it. What the count
/// decides is only the picture - a strip over a column of one is a switch with nothing
/// to switch to, and the band it stands in is height taken from the window for nothing.
///
/// Both halves of the strip read this and no other predicate ([`crate::model::layout`]'s
/// `column_area`, which takes the band out, and its `strip_at`, which draws in it), so
/// the height given up and the height drawn cannot part company.
pub(crate) fn stacked(col: &Column) -> bool {
    col.tabbed && col.windows.len() > 1
}

/// Is window `j` of this column a non-visible tab? This is presence reason 3, and this
/// is the one place it is decided.
///
/// A column that is not tabbed has no hidden tabs, and a tabbed column of one hides
/// nothing - the two modes just look identical there, with no special casing.
pub(crate) fn hidden(col: &Column, j: usize) -> bool {
    col.tabbed && j != col.focus
}

/// How the column's height is split between its windows, **in either display mode**.
///
/// Normal is the ordinary distribution and nothing else. Tabbed splits nothing: every
/// tab is asked for the column's whole height and none of them stacks under another, so
///
/// * `top_of` sums zeros and every tab lands at the column's top edge - the visible one
///   gets the column's geometry, and the hidden ones are at a rectangle a test would
///   call present, which is precisely what leaves reason 3 the only thing parking them;
/// * the derived vertical offset comes out zero without a rule saying so, which is
///   "switching a column to tabbed makes overflow impossible" (CONTEXT.md) falling out
///   of the arithmetic rather than being asserted next to it.
///
/// The fixed height shares are not consulted and not touched: a tab shows at the
/// column's geometry, not at half of it, and toggling back distributes by the normal
/// rules again because the shares were never anybody's to spend.
pub(crate) fn plan(col: &Column, inputs: &[HeightInput], viewport_h: f64) -> HeightPlan {
    if !col.tabbed {
        return distribute(viewport_h, inputs);
    }
    let visible = inputs.get(col.focus);
    HeightPlan {
        requests: vec![viewport_h; inputs.len()],
        // The stacking contribution of each tab, which in tabbed mode is nothing at all.
        heights: vec![0.0; inputs.len()],
        // The column's actual height is the visible tab's own - however many windows
        // the column holds it takes no more height than one, which is the point of the mode.
        total: viewport_h.max(visible.map_or(0.0, |i| i.floor)),
    }
}
