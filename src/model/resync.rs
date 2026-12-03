//! **Reality resync**: what a change of the world does to the model.
//!
//! Monitor plug and unplug, a monitor's scale change, sleep and wake, an RDP session
//! coming and going, a fast user switch - every one of them arrives here as one
//! [`crate::model::events::DomainEvent::Topology`], and every one of them is a resync
//! and **never an exit** (spec, "Lifecycle, watchdog, rescue").
//!
//! Almost all of a resync is already written elsewhere and is deliberately not
//! repeated here:
//!
//! * **recompute the viewports** - width presets are *fractions* of a monitor's work
//!   area and are resolved afresh on every pass ([`crate::model::width`]), height
//!   shares are fractions of its height ([`crate::model::height`]), and the vertical
//!   offset is derived. A scale change therefore recomputes presets and carries custom
//!   widths and shares over without one line of code knowing that a scale exists.
//! * **re-park what must be parked** - presence is derived from three model facts on
//!   every pass ([`crate::model::presence`]), so a shrunken viewport re-parks and an
//!   over-wide or over-tall column stays legal, in the *same* pass as the strip.
//! * **the stateless rescue scan for what must not** - one function with one home
//!   (`crate::model::rescue`), and the resync is simply another caller of it. What the
//!   model contributes is the list of windows the scan must leave alone: while the
//!   manager is alive its own dead-parked windows are off the desktop *by design*, and
//!   a rescue that dragged them back would fight the very layout it just recomputed.
//!
//! What is left - and all that lives in this file - is the one thing no per-pass
//! arithmetic can do: a monitor that is **gone** takes nothing with it. Its workspaces
//! migrate to the primary monitor **as wholes**, and they come back when it does.
//!
//! Two guarantees carry the migration and neither may be simplified away:
//!
//! * **Nothing on any other monitor is renumbered.** Migrated workspaces are appended
//!   *below* the primary's own list, so every index above them is the index it was;
//!   numbering is per monitor and no list is ever consulted across its key.
//! * **A workspace remembers where it came from, and which of the ten it was.** One tag
//!   - `Workspace::origin` - is the whole of "and return to its own slot when it comes
//!   back". It survives a second unplug (the primary itself disappearing re-exiles the
//!   guests without retagging them), which is what makes undock-then-redock-in-any-order
//!   land right. The slot is half the tag because the slots are fixed (ADR 0003): with
//!   the monitor alone, "in the order they left in" was enough, and it no longer is.

use crate::model::events::MonitorDesc;
use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::workspace::{Workspace, Workspaces};

/// Move the workspaces of every monitor that is no longer there onto the primary, and
/// bring back the ones whose monitor has returned.
///
/// Returns every window that changed monitor, so the caller can re-file the one thing
/// it owns about it - which monitor its next column is sorted against.
///
/// With **no** monitors at all (an RDP session with no display, a machine mid-wake)
/// nothing is migrated: there is nowhere to migrate to, and the strip is held exactly
/// as it was until a monitor comes back. That is the "never an exit" rule at its
/// sharpest - the one case where doing nothing is the whole answer.
pub(crate) fn migrate(ws: &mut Workspaces, now: &[MonitorDesc]) -> Vec<(WindowId, MonitorId)> {
    let Some(home) = primary(now) else {
        return Vec::new();
    };
    let mut moved = Vec::new();

    // Renamed. The shell's `MonitorId` is the `HMONITOR`, and Windows hands every monitor
    // a new one across a display sleep: taken at face value each wake is an unplug plus a
    // plug of a stranger, and the old workspaces are exiled into the tail for good. A
    // newcomer standing exactly where a vanished monitor last stood **is** that monitor,
    // so it takes the old id's list and every exile tagged with it before `gone` runs.
    //
    // **By key first** (ADR 0004): a newcomer carrying the Monitor key of a vanished
    // monitor is that monitor wherever it stands, which is what keeps two monitors that
    // swapped handles on wake from swapping their workspaces. By bounds only when it has
    // no key or no vanished monitor carries it - and then never a vanished monitor whose
    // key some other newcomer carries, because that one is spoken for.
    let vanished = |ws: &Workspaces, m: MonitorId| {
        !now.iter().any(|n| n.id == m) && ws.knows(m)
    };
    for d in now {
        if ws.knows(d.id) {
            continue;
        }
        let by_key = d.key.as_deref().and_then(|k| ws.last_seen_as(k, |m| vanished(ws, m)));
        let old = by_key.or_else(|| {
            ws.last_seen_at(d.bounds, |m| {
                vanished(ws, m)
                    && !ws.key_of(m).is_some_and(|k| {
                        now.iter().any(|n| {
                            n.id != d.id
                                && n.key.as_deref().is_some_and(|nk| crate::model::config::same_key(nk, k))
                        })
                    })
            })
        });
        if let Some(old) = old {
            ws.rename(old, d.id);
            reseat(ws.list_mut(d.id), d.id, d.work_area, &mut moved);
        }
    }
    for d in now {
        ws.saw(d.id, d.bounds, d.key.as_deref());
    }

    // Gone. The list is taken away whole, so nothing lays out against a monitor that
    // is not there and no stale key survives into the next pass.
    let gone: Vec<MonitorId> = ws
        .monitor_ids()
        .into_iter()
        .filter(|m| !now.iter().any(|d| d.id == *m))
        .collect();
    let mut homeless = Vec::new();
    for m in gone {
        let mut list = ws.take_list(m);
        for (slot, w) in list.iter_mut().enumerate() {
            // `get_or_insert`, never a plain write: a workspace already in exile that is
            // exiled a second time still belongs to the monitor **and the slot** it
            // started on.
            w.origin.get_or_insert((m, slot));
        }
        homeless.extend(list);
    }

    // Returned. Its own workspaces are pulled out of wherever they were parked - a list
    // still standing, or one that went away in this very pass - and go back into **the
    // slots they left**: the slots are fixed (ADR 0003), so a window that was on the fifth
    // comes back on the fifth rather than on the first. This runs before the homeless are
    // taken in, so a returning monitor's own slots are its own before any guest looks for
    // an empty one.
    for d in now {
        let mut list = ws.take_exiles(d.id);
        let (mine, rest): (Vec<_>, Vec<_>) = homeless
            .into_iter()
            .partition(|w| w.origin.is_some_and(|(m, _)| m == d.id));
        homeless = rest;
        list.extend(mine.into_iter().map(|mut w| (w.origin.take().map_or(0, |o| o.1), w)));
        if list.is_empty() {
            continue;
        }
        for (_, w) in list.iter_mut() {
            reseat(std::slice::from_mut(w), d.id, d.work_area, &mut moved);
        }
        ws.reinstate(d.id, list);
    }

    reseat(&mut homeless, home.id, home.work_area, &mut moved);
    ws.absorb(home.id, homeless);

    // Stayed, but changed size (a resolution or a work-area change on the same handle).
    // A shown float is moved by Windows itself and observed; a float parked with a hidden
    // workspace is not, and would come back where the old, larger monitor reached.
    for d in now {
        for w in ws.list_mut(d.id).iter_mut() {
            for (_, rect) in w.floats.iter_mut() {
                *rect = rect.nudged_into(d.work_area);
            }
        }
    }

    moved
}

/// Where a homeless workspace goes. The same answer as [`crate::model::rescue`] gives
/// one level down, for the same reason: "the monitor that disappeared" is a workspace
/// move, not a special case (CONTEXT.md).
fn primary(monitors: &[MonitorDesc]) -> Option<&MonitorDesc> {
    monitors
        .iter()
        .find(|m| m.primary)
        .or_else(|| monitors.first())
}

/// Everything that has to be said about a list of workspaces that changed monitor.
///
/// Columns need nothing: their widths are fractions or custom numbers and their
/// rectangles are computed from the new monitor on the next pass. **Floats do**: their
/// rectangle is the one piece of geometry the model *stores* (CONTEXT.md - the model is
/// a courier here, not an author), and a monitor that is gone took its coordinates with
/// it. What the courier will put back has to be somewhere the user can see, so the
/// stored rectangle is moved - not resized - into the new work area.
fn reseat(
    list: &mut [Workspace],
    to: MonitorId,
    work: Rect,
    moved: &mut Vec<(WindowId, MonitorId)>,
) {
    for w in list.iter_mut() {
        for c in &w.strip {
            moved.extend(c.windows.iter().map(|id| (*id, to)));
        }
        for (id, rect) in w.floats.iter_mut() {
            *rect = rect.nudged_into(work);
            moved.push((*id, to));
        }
    }
}

