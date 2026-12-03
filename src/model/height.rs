//! Window height inside a column, and the column's derived vertical offset.
//!
//! Settled by issue `20-column-vertical-overflow.md`. The Y axis takes the whole
//! structure of the X axis - assigned versus actual, one pass, no iteration - and
//! changes exactly two things: the column's actual height is the **sum** of its
//! windows' heights (they sit under one another, not on top of one another), and the
//! column is finite, so a column taller than the viewport is a legal, normal state.

use crate::model::geom::minimal_shift;

/// A window's assigned height. A property of the **window**, not of the column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AssignedHeight {
    /// Splits whatever the fixed ones left over, equally with the other autos.
    Auto,
    /// A fraction of the **viewport's** height, never a pixel count: a workspace
    /// moving to a monitor of another height then survives with nothing to
    /// recompute.
    Share(f64),
}

impl AssignedHeight {
    /// A fixed share dies with the window's membership of the column: a window moved
    /// to another column is auto again. Keeping the share would need a rule for when
    /// to forget it, and there is no honest trigger for one (issue 17, same reason
    /// the width floor is not remembered either).
    pub const fn on_leaving_column() -> Self {
        AssignedHeight::Auto
    }
}

/// One window's height inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeightInput {
    pub assigned: AssignedHeight,
    /// The height it last landed at when asked for less - its floor, reality's fact.
    /// Zero when the window has no floor worth speaking of.
    pub floor: f64,
}

impl HeightInput {
    pub fn auto(floor: f64) -> Self {
        HeightInput {
            assigned: AssignedHeight::Auto,
            floor,
        }
    }

    pub fn share(share: f64, floor: f64) -> Self {
        HeightInput {
            assigned: AssignedHeight::Share(share),
            floor,
        }
    }
}

/// How one column's height is split between its windows.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightPlan {
    /// What each window is **asked** for: its share of the viewport, the floor left
    /// out. Exactly as on the X axis, the assigned number is asked for again on every
    /// placement and never replaced by the observed one - which is what discovers a
    /// window whose floor dropped for free, and what stops the strip re-writing itself
    /// forever when a window's floor is the very number we asked it for.
    pub requests: Vec<f64>,
    /// Where each window ends up once its own floor is taken into account,
    /// position-matched with the input. This, never the request, is what stacks the
    /// windows under one another and sums into the column's height.
    pub heights: Vec<f64>,
    /// The column's actual height: the **sum**. Larger than the viewport is legal.
    pub total: f64,
}

impl HeightPlan {
    /// The top edge of window `index` in the column's own coordinates.
    pub fn top_of(&self, index: usize) -> f64 {
        self.heights[..index].iter().sum()
    }
}

/// Distribute a viewport's height between one column's windows. **One pass, no
/// iteration, ever.**
///
/// Fixed shares take theirs; the auto windows split the remainder equally; every
/// window lands on its own floor if its share came out below it. "The sum exceeds
/// the viewport" is legal overflow, not an unfinished equalization - which is why a
/// second pass is needed in no case at all.
pub fn distribute(viewport_h: f64, windows: &[HeightInput]) -> HeightPlan {
    let fixed_total: f64 = windows
        .iter()
        .filter_map(|w| match w.assigned {
            AssignedHeight::Share(s) => Some(s * viewport_h),
            AssignedHeight::Auto => None,
        })
        .sum();
    let auto_count = windows
        .iter()
        .filter(|w| w.assigned == AssignedHeight::Auto)
        .count();
    let each_auto = if auto_count == 0 {
        0.0
    } else {
        (viewport_h - fixed_total).max(0.0) / auto_count as f64
    };

    let requests: Vec<f64> = windows
        .iter()
        .map(|w| match w.assigned {
            AssignedHeight::Share(s) => s * viewport_h,
            AssignedHeight::Auto => each_auto,
        })
        .collect();
    let heights: Vec<f64> = requests
        .iter()
        .zip(windows)
        .map(|(r, w)| r.max(w.floor))
        .collect();

    let total = heights.iter().sum();
    HeightPlan {
        requests,
        heights,
        total,
    }
}

/// The column's vertical offset: **derived, never stored**.
///
/// The smallest shift that brings the column's focused window entirely into the
/// viewport, computed per column from that column's own focused window. There is no
/// vertical scroll gesture and nothing to own - focus already belongs to the
/// workspace, so a workspace returns looking exactly as it was left.
///
/// A focused window taller than the viewport cannot be shown entirely; it aligns
/// with the viewport's **top** edge.
pub fn vertical_offset(window_top: f64, window_h: f64, viewport_h: f64) -> f64 {
    minimal_shift(0.0, window_top, window_h, viewport_h)
}
