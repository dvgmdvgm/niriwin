//! Rescue: bringing a window that lies wholly outside the desktop back onto it,
//! **without reference to the model** (CONTEXT.md). Rescue asks only "is this window
//! off the desktop", never "where did it belong".
//!
//! Everything here is a pure function over a list of windows the shell just looked at.
//! That is what lets the same code serve three callers that know nothing about each
//! other: the watchdog after the manager died however it died, the clean exit, and
//! the startup scan. It is idempotent - run against a healthy desktop it finds
//! nothing and does nothing - so no caller has to explain why it ran.
//!
//! **A minimized window is never a candidate, whatever its coordinates say.** A
//! minimized window lies outside the virtual desktop *by construction of Windows*, so
//! a coordinate test alone would tear every minimized window on the desktop out of the
//! taskbar. The measured coordinates are `(-32000,-32000) 160x24` at 96 dpi and
//! `(-49280,-48000) 240x36` for a non-PMv2 window under a scaled monitor (issues 11
//! and 18): the constant is not a constant, which is why the discriminator is the
//! iconic flag and never the numbers.

use std::collections::BTreeMap;

use crate::model::attrs::WindowAttrs;
use crate::model::episode::MATCH_EPS;
use crate::model::events::MonitorDesc;
use crate::model::predicate::{verdict_in, Placement};
use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::{BatchEntry, Target};

/// One window as the stateless scan saw it. No history, no model, no placement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    pub id: WindowId,
    /// Extended frame bounds, as every other geometry in this program.
    pub frame: Rect,
    /// Reality's authorship, read from the iconic flag alone.
    pub minimized: bool,
    /// The monitor the shell resolved as nearest. For a window parked beyond the
    /// desktop edge this is the monitor it was parked behind, which is exactly the
    /// monitor its column belonged to - so the cascade is per monitor for free.
    pub monitor: MonitorId,
}

/// The cascade offset per window, and how many steps before it starts over. Windows'
/// own cascade uses the same shape; the numbers matter only in that two rescued
/// windows must not land exactly on top of each other.
pub const CASCADE_STEP: f64 = 24.0;
pub const CASCADE_WRAP: usize = 10;

/// **The rescue predicate.** Fully outside the virtual desktop, and not minimized.
///
/// The three guards are all load-bearing:
///
/// * `minimized` first, and on its own - see the module note.
/// * an empty frame tells us nothing (a window mid-creation, a read that came back
///   degenerate), and "tells us nothing" is never a reason to move something.
/// * an empty desktop means we could not read the monitors at all; with no desktop to
///   be outside of, every window would qualify.
pub fn needs_rescue(frame: Rect, minimized: bool, desktop: Rect) -> bool {
    if minimized || frame.is_empty() || desktop.is_empty() {
        return false;
    }
    !frame.intersects(&desktop)
}

/// **Who the scan looks at.** What the selection predicate would take into a column, with
/// a window of some monitor's own size counting as an application's fullscreen - so a
/// borderless fullscreen window dead-parked by the model comes back too. Owned and tool
/// windows stay out. No rule is consulted: rescue runs when there is no rule set left.
pub fn is_candidate(a: &WindowAttrs, frame: Rect, monitors: &[MonitorDesc]) -> bool {
    let monitor_sized = monitors.iter().any(|m| {
        (frame.w - m.bounds.w).abs() <= MATCH_EPS && (frame.h - m.bounds.h).abs() <= MATCH_EPS
    });
    verdict_in(a, None, false, monitor_sized) == Ok(Placement::Column)
}

/// The virtual desktop as the bounding box of every monitor. Empty when there are no
/// monitors, which [`needs_rescue`] reads as "do not touch anything".
pub fn desktop_of(monitors: &[MonitorDesc]) -> Rect {
    monitors
        .iter()
        .map(|m| m.bounds)
        .reduce(|a, b| {
            Rect::from_edges(
                a.x.min(b.x),
                a.y.min(b.y),
                a.right().max(b.right()),
                a.bottom().max(b.bottom()),
            )
        })
        .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0))
}

/// The whole rescue, as a plan: who moves, and where to.
///
/// A rescued window is given a **position and no size** - the DPI order rule of issue
/// 13 holds here as everywhere, and the window's own size is none of our business
/// anyway: we are putting it back, not laying it out.
pub fn plan(candidates: &[Candidate], monitors: &[MonitorDesc]) -> Vec<BatchEntry> {
    let desktop = desktop_of(monitors);
    let mut placed: BTreeMap<MonitorId, usize> = BTreeMap::new();
    let mut out = Vec::new();

    for c in candidates {
        // On no monitor at all, not merely outside their bounding box: a desk whose
        // monitors leave a hole in the box (a shorter one beside a taller one) hides a
        // window there as surely as off the edge does (audit F-MON-7).
        let on_a_screen = monitors.iter().any(|m| c.frame.intersects(&m.bounds));
        if c.minimized || c.frame.is_empty() || desktop.is_empty() || on_a_screen {
            continue;
        }
        let Some(home) = home_monitor(c.monitor, monitors) else {
            continue;
        };
        let n = placed.entry(home.id).or_insert(0);
        let k = (*n % CASCADE_WRAP) as f64;
        *n += 1;
        out.push(BatchEntry {
            id: c.id,
            target: Target::MoveOnly {
                x: home.work_area.x + CASCADE_STEP * k,
                y: home.work_area.y + CASCADE_STEP * k,
            },
        });
    }
    out
}

/// Where a rescued window lands: its own monitor, or the primary one if that monitor
/// is gone. "The monitor that disappeared" is a workspace move, not a special case
/// (CONTEXT.md), and this is the same answer one level down.
fn home_monitor(monitor: MonitorId, monitors: &[MonitorDesc]) -> Option<&MonitorDesc> {
    monitors
        .iter()
        .find(|m| m.id == monitor)
        .or_else(|| monitors.iter().find(|m| m.primary))
        .or_else(|| monitors.first())
}

/// The file in `.\data\` naming the windows that carry a NiriWin window region (seam-edge/05).
pub const CUT_RECORD: &str = "seam-cuts.txt";

/// One line per window: its id and the process that owned it, so a handle recycled by
/// another process after a crash is not mistaken for ours.
pub fn render_cut_record(windows: &[(WindowId, u32)]) -> String {
    windows.iter().map(|(i, pid)| format!("{} {}
", i.0, pid)).collect()
}

/// The recorded windows that still exist as the same process's: a stale, garbled or
/// process-less line names nothing and is skipped.
pub fn uncut_plan(record: &str, same_window: impl Fn(WindowId, u32) -> bool) -> Vec<WindowId> {
    record
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            Some((WindowId(f.next()?.parse().ok()?), f.next()?.parse::<u32>().ok()?))
        })
        .filter(|(id, pid)| same_window(*id, *pid))
        .map(|(id, _)| id)
        .collect()
}
