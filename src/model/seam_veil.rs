//! The arithmetic of a seam-crossing window's veil and region: pure, so the shell only
//! carries it out. The window keeps its whole rectangle; the part past its monitor's
//! horizontal edge is veiled (an overlay) and cut from input (a window region).

use crate::model::events::MonitorDesc;
use crate::model::geom::Rect;

/// Room for the DWM shadow around the overhang, held in every probe.
pub const SHADOW_MARGIN: f64 = 40.0;

/// `seams` is `[left, right]`: whether that edge of the monitor borders another monitor.
/// Only a seam is veiled, cut or trimmed; the outer edge of the desktop is a peeking edge.
///
/// `[left, right]` veil rectangles for a window's real `frame` on `monitor`: the overhang
/// past each seam edge, plus the shadow margin. A column wider than its monitor has both.
pub fn veils(frame: Rect, monitor: Rect, seams: [bool; 2]) -> [Option<Rect>; 2] {
    let (top, bottom) = (frame.y - SHADOW_MARGIN, frame.bottom() + SHADOW_MARGIN);
    [
        (seams[0] && frame.x < monitor.x)
            .then(|| Rect::from_edges(frame.x - SHADOW_MARGIN, top, monitor.x, bottom)),
        (seams[1] && frame.right() > monitor.right())
            .then(|| Rect::from_edges(monitor.right(), top, frame.right() + SHADOW_MARGIN, bottom)),
    ]
}

/// What the user sees of `whole`: trimmed horizontally to `monitor` on each seam side.
pub fn visible(whole: Rect, monitor: Rect, seams: [bool; 2]) -> Rect {
    let l = if seams[0] { whole.x.max(monitor.x) } else { whole.x };
    let r = if seams[1] { whole.right().min(monitor.right()) } else { whole.right() };
    Rect::from_edges(l, whole.y, r, whole.bottom())
}

/// The visible part of `window` (its window rectangle) cut at `monitor`'s seams, in window
/// coordinates, which is what `SetWindowRgn` takes.
pub fn region(window: Rect, monitor: Rect, seams: [bool; 2]) -> Rect {
    let v = visible(window, monitor, seams);
    Rect::from_edges(v.x - window.x, 0.0, v.right() - window.x, window.h)
}

/// The monitor across the left (`right == false`) or right seam of `monitor`: the nearest
/// one beyond that edge. `None` is the outer edge of the desktop.
pub fn across<'a>(monitors: &'a [MonitorDesc], monitor: &MonitorDesc, right: bool) -> Option<&'a MonitorDesc> {
    let others = monitors.iter().filter(|o| o.id != monitor.id);
    if right {
        others.filter(|o| o.bounds.x >= monitor.bounds.right()).min_by(|a, b| a.bounds.x.total_cmp(&b.bounds.x))
    } else {
        others.filter(|o| o.bounds.right() <= monitor.bounds.x).max_by(|a, b| a.bounds.right().total_cmp(&b.bounds.right()))
    }
}

/// A source window's share of a veil: `(destination in veil coordinates, rcSource in the
/// source's own coordinates)`. `None` when the source does not reach into the veil.
pub fn crop(veil: Rect, source: Rect) -> Option<(Rect, Rect)> {
    let (l, t) = (veil.x.max(source.x), veil.y.max(source.y));
    let (r, b) = (veil.right().min(source.right()), veil.bottom().min(source.bottom()));
    (r > l && b > t).then(|| {
        (
            Rect::from_edges(l - veil.x, t - veil.y, r - veil.x, b - veil.y),
            Rect::from_edges(l - source.x, t - source.y, r - source.x, b - source.y),
        )
    })
}

/// The windows a veil is drawn from: `top_down` is a z-order snapshot `(handle, window
/// rectangle, frame, shown)`; the result is bottom first, without `exclude` (the crossing
/// window), hidden ones and ones whose frame does not reach into `veil`, each with its window
/// rectangle (what a thumbnail's source is measured in). Equal lists mean the picture is still true.
///
/// The frame decides, not the window rectangle: a window flush with the seam reaches past it
/// only with its invisible resize border, and drawn into the veil that strip let the next
/// crossing window show through it (recording 2026-11-15 00:04:13).
///
/// `crossing` is every window crossing a seam, with its own monitor: one reaches into the veil
/// only with its part on that monitor. Its overhang is not what is really there - drawn, a
/// window leaving the seam showed on the neighbour while the next one slid in under a new veil.
pub fn sources(top_down: &[(isize, Rect, Rect, bool)], veil: Rect, exclude: isize, crossing: &[(isize, Rect)]) -> Vec<(isize, Rect)> {
    let reach = |h: isize, f: Rect| match crossing.iter().find(|(c, _)| *c == h) {
        Some((_, own)) => crop(veil, visible(f, *own, [true, true])).is_some(),
        None => crop(veil, f).is_some(),
    };
    top_down
        .iter()
        .rev()
        .filter(|(h, _, f, shown)| *shown && *h != exclude && reach(*h, *f))
        .map(|(h, r, _, _)| (*h, *r))
        .collect()
}

/// A veil wanted at `b` while it stands at `a` stays put: within a pixel on every edge. The
/// model's rectangle and the measured frame differ by a fraction of one, and moving the veil
/// for that rebuilt it under a window already on the seam, which showed through for a frame.
pub fn stays(a: Rect, b: Rect) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.right(), b.right()), (a.bottom(), b.bottom())]
        .iter()
        .all(|(p, q)| (p - q).abs() <= 1.0)
}

/// Where a veil goes to be the lowest of the topmost band: right after the window this names (`None`: the
/// band is empty). `top_down` is the visible z-order `(handle, topmost)`. `aside` are the windows crossing a
/// seam and every veil: a veil lies *over* its crossing window, so one that is itself always on top is no
/// floor to get under. Counted, it was put under the window here and the window put back under it by the
/// same pass, on every event for as long as it stood on the seam.
pub fn floor(top_down: &[(isize, bool)], aside: &[isize]) -> Option<isize> {
    top_down.iter().take_while(|w| w.1).filter(|w| !aside.contains(&w.0)).last().map(|w| w.0)
}

/// Whether `veil` stands where [`floor`] would put it: nothing topmost under it but `aside`.
pub fn on_floor(top_down: &[(isize, bool)], veil: isize, aside: &[isize]) -> bool {
    let under = top_down.iter().skip_while(|w| w.0 != veil).skip(1);
    under.take_while(|w| w.1).all(|w| aside.contains(&w.0))
}

/// What stands while the batch moves the window: cover first, uncover last. The union of the
/// old and new veil per side; the shell sets `new` once the window has moved.
pub fn cover_first(old: [Option<Rect>; 2], new: [Option<Rect>; 2]) -> [Option<Rect>; 2] {
    [0, 1].map(|i| match (old[i], new[i]) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b),
    })
}
