//! The strip: an infinite, **continuous** horizontal axis of columns in logical
//! pixels, origin at the left edge of the first column. One strip per workspace.
//!
//! Continuous, not indexed: mid-scroll the offset is fractional and "between column
//! 2 and 3" is a real position, not an error state. A strip with zero columns is
//! still a strip. A column of one window is a column like any other - there is no
//! branch on the count anywhere below.
//!
//! Every width here is an **actual** width (issue 17): where the next column starts,
//! whether a column fits, where it parks and whether it may peek are all decided by
//! the width its windows landed at, never by the one that was asked for.

use crate::model::config::CenterFocusedColumn;
use crate::model::geom::{minimal_shift, Rect};

/// The left edge of each column on the strip.
pub fn positions(actual_widths: &[f64], gap: f64) -> Vec<f64> {
    let mut x = 0.0;
    let mut out = Vec::with_capacity(actual_widths.len());
    for w in actual_widths {
        out.push(x);
        // A column of no width is a **collapsed** one: every window in it is
        // minimized. It sits at its neighbour's edge and spends no gap either, or
        // the room it gave up would still be a gap wide.
        if *w > 0.0 {
            x += w + gap;
        }
    }
    out
}

/// How far the strip reaches. Zero for a zero-column strip - which is a strip, not a
/// null.
pub fn extent(actual_widths: &[f64], gap: f64) -> f64 {
    match actual_widths.len() {
        0 => 0.0,
        n => actual_widths.iter().sum::<f64>() + gap * (n - 1) as f64,
    }
}

/// The scroll offset that brings `[x, x + width]` fully into view, moving as little
/// as possible from `from`. A column wider than the viewport aligns to its left edge
/// - the same rule the vertical offset uses one axis over, and the same function.
pub fn scroll_to_show(x: f64, width: f64, viewport_w: f64, from: f64) -> f64 {
    minimal_shift(from, x, width, viewport_w)
}

/// **The offset that follows column `idx` into focus**, by niri's `center-focused-column`
/// (`layout/scrolling.rs`, `compute_new_view_offset_for_column`). `prev` is the column
/// focus came from. A column as wide as the view or wider is never centred: it aligns
/// as [`scroll_to_show`] aligns it.
pub fn follow_offset(
    mode: CenterFocusedColumn,
    xs: &[f64],
    widths: &[f64],
    idx: usize,
    prev: Option<usize>,
    viewport_w: f64,
    from: f64,
) -> f64 {
    let (x, w) = (xs[idx], widths[idx]);
    let fit = scroll_to_show(x, w, viewport_w, from);
    let centred = if w < viewport_w { x - (viewport_w - w) / 2.0 } else { fit };
    match (mode, prev) {
        (CenterFocusedColumn::Never, _) => fit,
        (CenterFocusedColumn::Always, _) => centred,
        (CenterFocusedColumn::OnOverflow, Some(p)) if p != idx => {
            // niri measures against the target's neighbour on the side focus came from.
            let s = if p > idx { (idx + 1).min(xs.len() - 1) } else { idx - 1 };
            let span = (x + w).max(xs[s] + widths[s]) - x.min(xs[s]);
            if span <= viewport_w { fit } else { centred }
        }
        (CenterFocusedColumn::OnOverflow, _) => fit,
    }
}

/// Where a column lands on screen. A column spans the viewport's full height; what
/// its windows do inside that span is [`window_rect`]'s business.
pub fn column_rect(strip_x: f64, width: f64, offset: f64, viewport: Rect) -> Rect {
    Rect::new(
        viewport.x + strip_x - offset,
        viewport.y,
        width,
        viewport.h,
    )
}

/// Where one window of a column lands on screen. `top` is its top edge in the
/// column's own coordinates, `v_offset` the column's derived vertical offset.
pub fn window_rect(column: Rect, top: f64, height: f64, v_offset: f64) -> Rect {
    Rect::new(column.x, column.y + top - v_offset, column.w, height)
}
