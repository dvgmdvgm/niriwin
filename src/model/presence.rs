//! Presence, parking, and the two kinds of edge.
//!
//! Presence is **always derived from the model, never stored**. There is no presence
//! field to set, toggle or resynchronise; adding one would create a fourth quantity
//! to fall out of step with the three facts below.

use crate::model::geom::{Rect, Viewport, COORD_MAX, COORD_MIN};
use crate::model::intents::Target;

/// The **three** reasons a window is parked. There is no fourth and there will not
/// be one: reason 1 is stated per *window*, and it swallows the column case whole
/// (issue 20 - stated per column it would have missed the window scrolled out of an
/// over-tall column, whose column is on screen while the window is not).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ParkReason {
    /// 1. Its own rectangle does not intersect the viewport.
    OffViewport,
    /// 2. Its workspace is not the one its monitor is showing.
    WorkspaceNotShown,
    /// 3. It is a non-visible tab of a tabbed column.
    HiddenTab,
}

impl ParkReason {
    pub fn as_str(self) -> &'static str {
        match self {
            ParkReason::OffViewport => "off-viewport",
            ParkReason::WorkspaceNotShown => "workspace-not-shown",
            ParkReason::HiddenTab => "hidden-tab",
        }
    }
}

impl std::fmt::Display for ParkReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether a window is currently on the desktop where the user can see it.
///
/// Parking in v0 is always **dead**: the window sits beyond the virtual desktop
/// edge, no sliver anywhere, so its image stops advancing about a second later while
/// the window stays alive to every API. Live parking was measured out in issue 09.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Present,
    Parked(ParkReason),
}

impl Presence {
    pub fn is_parked(self) -> bool {
        matches!(self, Presence::Parked(_))
    }
}

/// Everything presence is derived from. Nothing here is presence itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresenceInput {
    /// The window's own rectangle, in virtual-desktop logical coordinates.
    pub rect: Rect,
    /// The work area of the monitor showing the workspace.
    pub viewport: Rect,
    /// Whether the monitor is currently showing this window's workspace.
    pub workspace_shown: bool,
    /// Whether the window is a non-visible tab of a tabbed column.
    pub hidden_tab: bool,
}

/// The three reasons, in the only order that makes sense: if the workspace is not
/// shown at all, its windows' rectangles say nothing, and a hidden tab is stacked
/// under the visible one where a rectangle test would call it present.
pub fn presence(i: &PresenceInput) -> Presence {
    if !i.workspace_shown {
        return Presence::Parked(ParkReason::WorkspaceNotShown);
    }
    if i.hidden_tab {
        return Presence::Parked(ParkReason::HiddenTab);
    }
    if !i.rect.intersects(&i.viewport) {
        return Presence::Parked(ParkReason::OffViewport);
    }
    Presence::Present
}

/// What the *placement* rule makes of a rectangle that does not fit the viewport.
///
/// Presence asks "does the user see any of it"; this asks "may we leave it there".
/// The two are different questions and both are needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeVerdict {
    /// Wholly inside the viewport's work area.
    Inside,
    /// Overhangs, but only past an edge of the virtual desktop or into its own
    /// monitor's taskbar strip. The **peeking edge**: shown, not parked, on X and Y
    /// alike.
    Peeking,
    /// Overhangs onto a neighbouring monitor. At an internal seam a column is fully
    /// inside or **parked** - anything else lays it out on someone else's screen at
    /// full height.
    CrossesSeam,
}

/// The outer peeking edge versus the internal monitor seam.
///
/// `ponytail:` `desktop` is the virtual desktop's bounding box, not a union of
/// monitor rectangles. In an L-shaped arrangement the hole in the box reads as a
/// seam, so a column there parks instead of spilling - the conservative direction,
/// and a union goes in only if such a layout is ever actually met.
pub fn edge_verdict(rect: Rect, v: &Viewport, desktop: Rect) -> EdgeVerdict {
    // Per side: how far past the work area does it hang, and what is out there.
    let sides = [
        // (overhangs, still inside its own monitor, the monitor edge is the desktop edge)
        (
            rect.x < v.work_area.x,
            rect.x >= v.monitor.x,
            v.monitor.x <= desktop.x,
        ),
        (
            rect.y < v.work_area.y,
            rect.y >= v.monitor.y,
            v.monitor.y <= desktop.y,
        ),
        (
            rect.right() > v.work_area.right(),
            rect.right() <= v.monitor.right(),
            v.monitor.right() >= desktop.right(),
        ),
        (
            rect.bottom() > v.work_area.bottom(),
            rect.bottom() <= v.monitor.bottom(),
            v.monitor.bottom() >= desktop.bottom(),
        ),
    ];

    let mut verdict = EdgeVerdict::Inside;
    for (overhangs, within_monitor, monitor_edge_is_desktop_edge) in sides {
        if !overhangs {
            continue;
        }
        // Past the work area but still on this monitor: the taskbar strip or another
        // reserved bar. The panel is topmost and covers it - not a seam, and not the
        // model's business.
        if within_monitor || monitor_edge_is_desktop_edge {
            verdict = EdgeVerdict::Peeking;
        } else {
            return EdgeVerdict::CrossesSeam;
        }
    }
    verdict
}

/// Dead parking needs no sliver, and must not leave one: a window with >= 4 px of
/// frame inside the desktop keeps painting (measured in issue 05), and a sliver
/// would have to be drawn on top of what the user is actually looking at.
pub const PARK_MARGIN: f64 = 8.0;

/// Where a parked window goes: wholly beyond the virtual desktop edge its own monitor
/// touches, so its nearest display is still its own.
///
/// Windows (and a game that re-homes by its nearest display, SDL does: cs2 parked past
/// the far edge came back on the other monitor) answers "which monitor" with the
/// nearest one. Left/right edges the home monitor touches come first, then above/
/// below; a monitor touching no edge parks past the one nearest its centre. A side
/// that would leave the OS coordinate range falls through to the next. Left/right keeps
/// the window's `y`, above/below its `x` clamped into the home monitor's span, so the
/// window does not wander between parkings. `rect` is the window's own rectangle: only
/// its size, `x` and `y` are read - a parked window is never given a size.
pub fn park_point(desktop: Rect, home: Rect, rect: Rect) -> (f64, f64) {
    let (cx, cy) = (home.x + home.w / 2.0, home.y + home.h / 2.0);
    // A window wider than home is centred on it, so its centre (what "nearest" reads) stays home's.
    let x_in_span = if rect.w >= home.w { home.x + (home.w - rect.w) / 2.0 } else { rect.x.min(home.right() - rect.w).max(home.x) };
    // (qualifies, horizontal, distance of the home centre, origin, fits the OS range)
    // in tie order: right before left, below before above.
    let side = |touches: bool, horizontal: bool, dist: f64, o: (f64, f64)| {
        let fits = o.0 >= COORD_MIN as f64
            && o.1 >= COORD_MIN as f64
            && o.0 + rect.w <= COORD_MAX as f64
            && o.1 + rect.h <= COORD_MAX as f64;
        (touches, horizontal, dist, o, fits)
    };
    let mut sides = [
        side(home.right() >= desktop.right(), true, desktop.right() - cx, (desktop.right() + PARK_MARGIN, rect.y)),
        side(home.x <= desktop.x, true, cx - desktop.x, (desktop.x - rect.w - PARK_MARGIN, rect.y)),
        side(home.bottom() >= desktop.bottom(), false, desktop.bottom() - cy, (x_in_span, desktop.bottom() + PARK_MARGIN)),
        side(home.y <= desktop.y, false, cy - desktop.y, (x_in_span, desktop.y - rect.h - PARK_MARGIN)),
    ];
    // Qualifying first, horizontal before vertical among them, then nearest; the sort is
    // stable, so ties keep the order above.
    sides.sort_by(|a, b| {
        (!a.0, !(a.0 && a.1)).cmp(&(!b.0, !(b.0 && b.1))).then(a.2.total_cmp(&b.2))
    });
    sides.iter().find(|s| s.4).unwrap_or(&sides[0]).3
}

/// **The DPI order rule** (issue 13), in the one place it can be enforced.
///
/// A size travels only with the call that brings the window into the viewport. A
/// parked window is never given a size: resizing a window that *stays* parked behind
/// a differently-scaled monitor edge divides its size by the scale ratio, and the
/// error accumulates with every such write. The same size sent by the call that
/// unparks it arrives correct for every DPI-awareness class.
pub fn target_for(presence: Presence, rect: Rect, desktop: Rect, home: Rect) -> Target {
    match presence {
        Presence::Present => Target::MoveAndSize(rect),
        Presence::Parked(_) => {
            let (x, y) = park_point(desktop, home, rect);
            Target::MoveOnly { x, y }
        }
    }
}

