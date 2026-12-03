//! The seats: one window's place as the previous process left it, and the three lists
//! an intentional restart cannot read back off the desktop.
//!
//! A move out of [`super`] and nothing more (ticket 07). [`Seat`] is re-exported from
//! [`super`], so `crate::model::layout::Seat` still names it.

use crate::model::column::Fullscreen;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::strip::{column_rect, positions};
use crate::model::width::AssignedWidth;

use super::Layout;

/// One window's place, as the previous process left it.
///
/// This is what the persistent strip hands over and **nothing else is needed**: the
/// windows themselves have not moved, so only what cannot be read off the desktop
/// travels - which column order they were in (every parked column sits at the same
/// coordinate, so the desktop cannot say) and how wide their column was assigned.
///
/// Not `Copy`: the executable is a path, and a path is a `String`.
#[derive(Clone, Debug, PartialEq)]
pub struct Seat {
    pub window: WindowId,
    pub monitor: MonitorId,
    /// Which of the monitor's workspaces, counted from the top. Numbering is per
    /// monitor, and no observation can recover it: every window of a hidden workspace
    /// is dead-parked at the same coordinate as every other.
    pub workspace: usize,
    /// **Which column of that workspace** (ticket 35). Without it a restored strip
    /// loses every column that held more than one window, because adoption puts each
    /// window in a column of its own and nothing afterwards says they belonged together.
    pub column: usize,
    /// Where the window's column sat **on the screen** - the same quantity a freshly
    /// observed window carries, so seated and new windows sort into one strip by one
    /// comparison.
    pub entry_x: f64,
    /// The column's assigned width, and `None` for a window that was **floating**: a
    /// float's seat exists for the sake of its workspace only, and the model does not
    /// author a float's geometry at all. Manual floating is deliberately not preserved,
    /// so a window whose seat says nothing about width is tiled at the ordinary default
    /// if the predicate now puts it in a column.
    pub width: Option<AssignedWidth>,
    /// The full path of the program the window belonged to, as far as it could be read.
    /// **Reality is checked line by line** (CONTEXT.md): Windows recycles handles, and a
    /// seat whose handle now belongs to a different program is dropped in silence.
    pub exe: Option<String>,
    /// The column was made fullscreen by the verb (`Fullscreen::Verb`). `App` fullscreen
    /// is never written: the application's own frame re-states it on observation.
    pub fullscreen: bool,
}

impl Layout {
    /// **The persistent strip, written.** Every managed window's place, in the one form
    /// the successor can act on: the screen coordinate of its column, which column of
    /// its workspace that was, and the column's assigned width. Nothing else is
    /// recorded, because nothing else is lost - the windows have not moved, and every
    /// other number is derived.
    /// Every monitor's EDID key, for the persistent strip to carry beside its handles.
    pub fn monitor_keys(&self) -> Vec<(MonitorId, String)> {
        self.monitors.iter().filter_map(|m| m.key.clone().map(|k| (m.id, k))).collect()
    }

    pub fn seats(&self) -> Vec<Seat> {
        let mut out = Vec::new();
        let exe_of = |w: &WindowId| self.managed.get(w).and_then(|r| r.exe.clone());
        for m in &self.monitors {
            // Every workspace, not only the one being shown: which workspace a window
            // belonged to is precisely what the desktop cannot be asked.
            let area = self.area(m);
            let widths = self.actual_widths(m.id, m);
            let xs = positions(&widths, self.gap(m));
            for (ws, w) in self.workspaces.list(m.id).iter().enumerate() {
                let shown = ws == self.workspaces.active_index(m.id);
                for (i, c) in w.strip.iter().enumerate() {
                    // Only the shown workspace has real screen coordinates to hand
                    // over; a hidden one's columns all sit at the parking spot, so
                    // their order travels as the order the seats are written in.
                    let x = if shown {
                        column_rect(xs[i], widths[i], w.offset, area).x
                    } else {
                        i as f64
                    };
                    for win in &c.windows {
                        out.push(Seat {
                            window: *win,
                            monitor: m.id,
                            workspace: ws,
                            column: i,
                            entry_x: x,
                            width: Some(c.width.assigned),
                            exe: exe_of(win),
                            fullscreen: matches!(c.fullscreen, Some(Fullscreen::Verb(_))),
                        });
                    }
                }
                // **The floating layer, for the sake of its workspace only** (ticket
                // 35). No width and no coordinate: the model is a courier for a float's
                // geometry, the window has not moved, and manual floating is
                // deliberately not preserved - so all this seat can honestly say is
                // which workspace the window was on.
                for win in w.floats.keys() {
                    out.push(Seat {
                        window: *win,
                        monitor: m.id,
                        workspace: ws,
                        column: 0,
                        entry_x: 0.0,
                        width: None,
                        exe: exe_of(win),
                        fullscreen: false,
                    });
                }
            }
        }
        out
    }

    /// Where each viewport sits on its strip - the other half of the handoff, and the
    /// half no observation could ever recover. One line per (monitor, workspace).
    pub fn viewport_offsets(&self) -> Vec<(MonitorId, usize, f64)> {
        let mut out = Vec::new();
        for m in self.workspaces.monitor_ids() {
            for (i, w) in self.workspaces.list(m).iter().enumerate() {
                out.push((m, i, w.offset));
            }
        }
        out
    }

    /// Which workspace each monitor is looking at. The third thing an intentional
    /// restart cannot read off the desktop.
    pub fn active_workspaces(&self) -> Vec<(MonitorId, usize)> {
        self.workspaces
            .monitor_ids()
            .into_iter()
            .map(|m| (m, self.workspaces.active_index(m)))
            .collect()
    }

    /// **The persistent strip, read.** Call before the first observation: a seat
    /// consumed after its window has already been adopted would be a second authority
    /// over the strip.
    ///
    /// Nothing is checked against reality here and nothing can be: this runs before the
    /// first monitor has been reported and before a single window has been looked at.
    /// The line-by-line check lives where the seat is consumed.
    pub fn seed_handoff(
        &mut self,
        seats: Vec<Seat>,
        offsets: Vec<(MonitorId, usize, f64)>,
        active: Vec<(MonitorId, usize)>,
    ) {
        self.handoff_columns.clear();
        for s in &seats {
            self.handoff_columns
                .entry((s.monitor, s.workspace, s.column))
                .or_default()
                .push(s.window);
        }
        self.handoff = seats.into_iter().map(|s| (s.window, s)).collect();
        for (m, ws, off) in offsets {
            self.workspaces.ensure(m, ws).offset = off;
        }
        for (m, ws) in active {
            self.workspaces.set_active(m, ws);
        }
    }
}
