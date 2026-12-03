//! Where the floating layer sits in the stack, and the one bit of state that moves it.
//!
//! Settled by issue `15-floating-layer-z-order.md`. The per-monitor stack, bottom to
//! top, is:
//!
//! ```text
//! strip windows          <- mutual z-order deliberately unmanaged, forever
//! floating layer         <- above the strip by default; MRU inside it is Windows'
//! curtain, second overlay
//! foreign topmost        <- not ours, never made ours
//! ```
//!
//! Three rules carry the file and none of them may be simplified away:
//!
//! * **The mutual z-order of strip windows is never touched.** Columns are tiled, their
//!   rectangles do not overlap, so their order means nothing. The only real boundary in
//!   the stack is floating against strip - which is the only one written here.
//! * **No automatic ever writes the `WS_EX_TOPMOST` bit**, in the raised state or the
//!   sunken one. `SetWindowPos(HWND_BOTTOM)` on a topmost window takes the bit away, and
//!   after a crash nobody could put it back (the watchdog's scan is stateless and knows
//!   nothing about it). Such a window is therefore never in a stacking list at all: it
//!   floats, it stays on top, and "everything went under the columns" is simply not
//!   executable for it. That is not an exception to the rule, it is the same answer -
//!   what the user pinned on top stays on top.
//!
//!   The ban is on the **automatics**, not on the program: the user's own pin gesture
//!   writes the bit and nothing else does (`Action::ToggleWindowPinned`). A bit this
//!   program did not put there is still never touched behind the user's back, and
//!   nothing here can tell its own pin from the application's - the glossary says there
//!   is no difference, so the read below is the whole of what either one means.
//! * **Raised and sunken is a state of the layer, never of a window.** There is no
//!   sunken window and no per-window sink: focusing one float raises the whole layer.
//!   The state rides on the viewport's monitor half - the gesture means "get out of my
//!   sight", and sight belongs to a monitor - is toggled by the user only, and does not
//!   survive a restart (this struct starts empty and is in no handoff).
//!
//! This module holds no membership and no geometry: both live in `Workspace::floats`
//! (ticket 32) and are read from there. A second store would be a second authority.
//!
//! **Raising is asked for on events, never on a clock.** Membership changing, a float
//! taking the foreground, a column taking the foreground, and the user's own toggle -
//! those four. A periodic re-assert was tried on the live desktop and reverted: Windows
//! will not put a foreign window above the *active* one at all, so a heartbeat is a
//! fight that never ends and never wins (see [`crate::shell::zorder`]).

use std::collections::{BTreeMap, BTreeSet};

use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::PlacementIntent;

/// The z-order half of the floating layer: which monitors are sunken, which windows are
/// untouchable, and what was last asked for.
#[derive(Debug, Default)]
pub(crate) struct Floating {
    /// Monitors whose layer the user has sunk. **Empty at startup, always** - the layer
    /// is raised by default and one keystroke brings it back, so there is nothing here
    /// worth persisting.
    sunken: BTreeSet<MonitorId>,
    /// Windows carrying a foreign always-on-top bit, as last observed.
    topmost: BTreeSet<WindowId>,
    /// The float the foreground is on, if it is on one. Focus of a *column* is the
    /// layout's own field; this is only ever read to answer "was the gesture aimed at
    /// the very window it is supposed to hide".
    focused: Option<WindowId>,
    /// The stack last asked for, per monitor. Z-order cannot be observed through the
    /// seam - no event reports it - so this memo is what keeps a quiet desktop quiet.
    wrote: BTreeMap<MonitorId, (bool, Vec<WindowId>)>,
}

impl Floating {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// A monitor woke under a new handle: its sunken layer is still sunken.
    pub(crate) fn rename(&mut self, from: MonitorId, to: MonitorId) {
        if self.sunken.remove(&from) {
            self.sunken.insert(to);
        }
        if let Some(w) = self.wrote.remove(&from) {
            self.wrote.insert(to, w);
        }
    }

    /// Reality's always-on-top bit, read on every observation like every other style
    /// bit. The predicate uses it to send the window to the layer; this side uses it to
    /// keep the window out of every call we make.
    pub(crate) fn note_topmost(&mut self, id: WindowId, yes: bool) {
        if yes {
            self.topmost.insert(id);
        } else {
            self.topmost.remove(&id);
        }
    }

    /// Is this window pinned, **as reality last showed it**? The pin gesture reads it
    /// to know which way it is toggling, and that read is the whole of the state the
    /// gesture has: there is no remembered pin anywhere in the model.
    pub(crate) fn is_pinned(&self, id: WindowId) -> bool {
        self.topmost.contains(&id)
    }

    /// The foreground moved. `None` means it landed on something that is not a float.
    pub(crate) fn note_focus(&mut self, id: Option<WindowId>) {
        self.focused = id;
    }

    pub(crate) fn focused_float(&self) -> Option<WindowId> {
        self.focused
    }

    pub(crate) fn forget(&mut self, id: WindowId) {
        self.topmost.remove(&id);
        if self.focused == Some(id) {
            self.focused = None;
        }
    }

    /// Sink a raised layer, raise a sunken one. **The user's gesture is the only caller**
    /// - the program never changes this on its own. Returns whether it is sunken now.
    pub(crate) fn toggle(&mut self, monitor: MonitorId) -> bool {
        if !self.sunken.insert(monitor) {
            self.sunken.remove(&monitor);
            return false;
        }
        true
    }

    /// Focusing a float raises the whole layer. There is no arrangement where one float
    /// is up while the rest of its layer is down - and Windows raises the window it
    /// activates anyway, so fighting it would be fighting for a state nobody asked for.
    pub(crate) fn raise(&mut self, monitor: MonitorId) {
        self.sunken.remove(&monitor);
    }

    pub(crate) fn is_sunken(&self, monitor: MonitorId) -> bool {
        self.sunken.contains(&monitor)
    }

    /// What this monitor's layer should look like now, or `None` when saying it again
    /// would be noise. `force` is the user's own gesture and a focus landing on a float:
    /// both must be written even when nothing in the model changed, because what moved
    /// was the desktop's z-order and the model cannot see that.
    ///
    /// ponytail: raising is one `HWND_TOP` per window in id order, so the layer's own
    /// MRU is flattened every time it is raised as a whole. Sorting the list by the
    /// windows' current z-order first is what preserves it, and that is a shell read
    /// (`GetWindow`/`GW_HWNDNEXT`) - it goes in when somebody actually notices.
    pub(crate) fn plan(
        &mut self,
        monitor: MonitorId,
        floats: Vec<WindowId>,
        force: bool,
    ) -> Option<PlacementIntent> {
        // A pinned window is never in the list: see the module doc. It keeps its bit,
        // it keeps its place above everything, and it is never sunk.
        let floats: Vec<WindowId> = floats
            .into_iter()
            .filter(|id| !self.topmost.contains(id))
            .collect();
        let now = (self.is_sunken(monitor), floats);
        let same = self.wrote.get(&monitor) == Some(&now);
        self.wrote.insert(monitor, now.clone());
        if (same && !force) || now.1.is_empty() {
            return None;
        }
        Some(PlacementIntent::FloatingLayer {
            monitor,
            floats: now.1,
            sunken: now.0,
        })
    }
}
