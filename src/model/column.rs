//! The column: what it is, and every verb that changes who is in it - consume, expel,
//! focus inside it, and the column's derived vertical offset.
//!
//! Settled by issue `20-column-vertical-overflow.md`. Nothing here is a new entity and
//! nothing here is a new state: the model deliberately does not branch on how many
//! windows a column holds (CONTEXT.md). Every function below reads exactly the same for
//! a column of one.
//!
//! Three rules carry the file:
//!
//! * **A fixed height share dies with the window's membership of the column.** Every
//!   function that moves a window between columns hands the id back so the layout can
//!   reset it; keeping the share would need a rule for when to forget it, and there is
//!   no honest trigger for one (issue 17, the same answer width gave).
//! * **The vertical offset is derived, never stored** - computed per column from that
//!   column's own focused window, so a workspace returns looking exactly as it was
//!   left. There is no vertical scroll gesture and nothing to own.
//! * **An over-tall column is legal.** It is not shrunk to slivers, not shed to the
//!   floating layer, and above all never switched to tabbed by the program: a mode the
//!   program flipped by itself would flip back on the next monitor of another height,
//!   and the display mode is something the user sees.

use crate::model::height::{vertical_offset, HeightPlan};
use crate::model::ids::WindowId;
use crate::model::width::ColumnWidth;

/// A vertical stack of windows sharing one width. One window is not a special case.
///
/// The data; the verbs that move it are the rest of this file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Column {
    pub(crate) windows: Vec<WindowId>,
    pub(crate) width: ColumnWidth,
    /// This column's own focused window, by index. The **vertical offset is derived
    /// from it** - per column, not only for the active one - which is why a workspace
    /// returns looking exactly as it was left with nothing stored anywhere.
    pub(crate) focus: usize,
    /// **The name config gave this column**, or `None` for the ordinary anonymous kind
    /// (ticket 23). It exists for one purpose - a window rule's `open-in-column` sends a
    /// window *into* the column by it - and it lives on the **column**, never on its
    /// windows: a window expelled from a named column is simply out of it, one consumed
    /// into it is simply in it, and neither is marked anywhere.
    ///
    /// It **dies with the column**, unlike a named workspace's, which lives while empty
    /// because a workspace is a place one can go to. An empty column is a hole of zero
    /// width with nothing to show itself by, so there is nothing for a name to survive on.
    pub(crate) name: Option<String>,
    /// The column's **display mode**: tabbed shows exactly its focused window and parks
    /// every other one as a non-visible tab. A property of the column and nothing more -
    /// membership, width, focus and every verb read the same in both modes. All of its
    /// logic lives in [`crate::model::tabbed`], and it is flipped by the user's verb
    /// alone: never on overflow, never on a window count, never on anything.
    pub(crate) tabbed: bool,
    /// **The column covers its monitor** (`App`: the application went fullscreen by itself
    /// and the model read it off an observed frame). Beside the display mode, and like it a
    /// property of the column alone: width, membership and focus read the same, so leaving
    /// fullscreen is clearing this and nothing else. Only the geometry reads it.
    pub(crate) fullscreen: Option<Fullscreen>,
}

/// Who made a column fullscreen, and the one window of it that is shown (its peers are
/// parked like non-visible tabs). `Verb` is our own toggle and shows the column's focused window.
/// Both name the window that made it so: when that window leaves the column, so does the state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fullscreen {
    App(WindowId),
    Verb(WindowId),
}

impl Fullscreen {
    pub(crate) fn window(self) -> WindowId {
        match self {
            Self::App(w) | Self::Verb(w) => w,
        }
    }
}

/// A window that is a column all by itself - which is an ordinary column, with no
/// special casing anywhere (CONTEXT.md). This is the only way a column is born.
pub(crate) fn single(id: WindowId) -> Column {
    Column {
        windows: vec![id],
        width: ColumnWidth::new(),
        focus: 0,
        // Anonymous. A name comes from config and is put on by the one caller that was
        // told one (ticket 23) - every other birth of a column, expel included, is this.
        name: None,
        // Normal, and only the user's verb ever changes that (ticket 30).
        tabbed: false,
        fullscreen: None,
    }
}

/// **Consume**: the neighbouring column's focused window joins the focused column at
/// the bottom, and **the focus stays where the user is** - on the column's own focused
/// window, which in a tabbed column stays the visible tab while the newcomer tucks under
/// it (the owner's call, 2026-12-08; niri's `consume-window-into-column` does the same).
/// The neighbour collapses by the normal rule when it loses its last window.
///
/// Its *focused* window rather than its first: an over-tall neighbour may have its
/// first window scrolled off the top, and pulling in a window the user cannot see
/// would be a different verb altogether.
///
/// `left` picks which neighbour is emptied, and is the **whole** difference between the
/// two consume verbs - there is no second copy of this function for the other hand.
///
/// Returns the window that changed column and where the consuming column now stands, so
/// the caller can drop the window's height share and keep addressing the right column:
/// emptying the neighbour on the *left* renumbers the strip under it.
pub(crate) fn consume(strip: &mut Vec<Column>, idx: usize, left: bool) -> Option<(WindowId, usize)> {
    let from = if left { idx.checked_sub(1)? } else { idx + 1 };
    let taken = {
        let c = strip.get_mut(from)?;
        let w = c.windows.remove(c.focus);
        c.focus = c.focus.min(c.windows.len().saturating_sub(1));
        w
    };
    let mut at = idx;
    if strip[from].windows.is_empty() {
        strip.remove(from);
        if left {
            at -= 1;
        }
    }
    let kept = strip.get(at)?.focus;
    let w = merge(strip, at, taken)?;
    // Joined at the bottom, so the index of the window the user was on is unchanged.
    strip[at].focus = kept;
    Some((w, at))
}

/// **Send** (niri's `consume-or-expel-window-left/right`): the focused column's window,
/// alone in it, joins the neighbour on `left`'s side at the bottom and becomes that
/// column's focused window. A column of more than one expels instead ([`expel`]). Returns
/// the window and the index of the column it now stands in.
pub(crate) fn send(strip: &mut Vec<Column>, idx: usize, left: bool) -> Option<(WindowId, usize)> {
    if strip.get(idx)?.windows.len() > 1 {
        return expel(strip, idx, left);
    }
    let to = if left { idx.checked_sub(1)? } else { idx + 1 };
    if to >= strip.len() {
        return None;
    }
    let w = strip.remove(idx).windows[0];
    // Removing the column on the left of the target renumbers the target under it.
    let to = if left { to } else { to - 1 };
    merge(strip, to, w).map(|w| (w, to))
}

/// **Reorder inside the column**: the focused window swaps with the one above or below
/// it, and the focus travels with it - the window being moved is the window the user is
/// looking at, and it stays that after the move.
///
/// A no-op at either end and on a column of one, exactly as focus stops at the ends of
/// the strip rather than wrapping. The columns of the strip are untouched: this is the
/// one verb of the pair that changes nothing about *which* column anything is in.
pub(crate) fn move_window(strip: &mut [Column], idx: usize, down: bool) -> Option<WindowId> {
    let col = strip.get_mut(idx)?;
    let to = if down {
        col.focus + 1
    } else {
        col.focus.checked_sub(1)?
    };
    if to >= col.windows.len() {
        return None;
    }
    col.windows.swap(col.focus, to);
    col.focus = to;
    col.windows.get(to).copied()
}

/// **Joining a column, and the only copy of it.** One window joins a column at its
/// bottom and becomes that column's focused window.
///
/// [`consume`] is this plus taking the window off the neighbour; the overview drop
/// (ticket 37) is this plus taking it off wherever in the model it was. A second
/// insertion path would be a second answer to "where in the column does it land".
pub(crate) fn merge(strip: &mut [Column], idx: usize, id: WindowId) -> Option<WindowId> {
    merge_at(strip, idx, usize::MAX, id)
}

/// [`merge`] at slot `at` of the column's windows (clamped to the bottom): where the overview's
/// join hint is drawn is where the window lands.
pub(crate) fn merge_at(strip: &mut [Column], idx: usize, at: usize, id: WindowId) -> Option<WindowId> {
    let col = strip.get_mut(idx)?;
    let at = at.min(col.windows.len());
    col.windows.insert(at, id);
    col.focus = at;
    Some(id)
}

/// **Expel**: the focused window leaves its column and becomes its own column beside
/// it, at its own default width. The exact inverse of [`consume`], which is what makes
/// the pair survive round-trips - and `left` is the same one word of difference there.
///
/// A one-window column has nothing to expel - it *is* the window's own column already -
/// so this is a no-op there rather than a special case with a different outcome.
///
/// Returns the window and the index of the column it now occupies.
pub(crate) fn expel(strip: &mut Vec<Column>, idx: usize, left: bool) -> Option<(WindowId, usize)> {
    let col = strip.get_mut(idx)?;
    if col.windows.len() < 2 {
        return None;
    }
    let w = col.windows.remove(col.focus);
    col.focus = col.focus.min(col.windows.len() - 1);
    let at = if left { idx } else { idx + 1 };
    strip.insert(at, single(w));
    Some((w, at))
}

/// Focus one window up or down inside a column. It stops at the ends exactly as focus
/// stops at the ends of the strip, and moves nothing: what the user sees move is the
/// column's derived vertical offset, recomputed from the new focus.
///
/// A tabbed column steps over the windows `minimized` names (ADR 0014); with none left
/// in that direction the step is a step past the end.
pub(crate) fn focus_window(
    strip: &mut [Column],
    idx: usize,
    down: bool,
    minimized: impl Fn(WindowId) -> bool,
) -> Option<WindowId> {
    let col = strip.get_mut(idx)?;
    let ok = |j: &usize| !(col.tabbed && minimized(col.windows[*j]));
    let next = if down {
        (col.focus + 1..col.windows.len()).find(ok)
    } else {
        (0..col.focus).rev().find(ok)
    };
    if let Some(j) = next {
        col.focus = j;
    }
    col.windows.get(col.focus).copied()
}

/// The column's vertical offset: the minimal shift bringing this column's own focused
/// window fully into the viewport, and zero when it is already there.
///
/// A window taller than the viewport cannot be shown entirely, so it aligns with the
/// viewport's **top** edge - the only thing "fully in" can mean then.
pub(crate) fn offset(plan: &HeightPlan, focus: usize, viewport_h: f64) -> f64 {
    if plan.heights.is_empty() {
        return 0.0;
    }
    let i = focus.min(plan.heights.len() - 1);
    vertical_offset(plan.top_of(i), plan.heights[i], viewport_h)
}
