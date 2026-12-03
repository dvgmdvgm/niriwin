//! Workspaces: the **vertical** axis of a monitor, and everything a strip has to
//! remember while nobody is looking at it.
//!
//! Settled by issue `14-workspace-model.md` and amended by
//! `docs/decisions/0003-ten-workspaces-to-a-monitor.md`, which replaced that ticket's
//! dynamic list with [`SLOTS`] fixed slots. Three rules carry the file and none of them
//! may be simplified away:
//!
//! * **Every one of a monitor's [`SLOTS`] workspaces exists, always.** It exists from
//!   the moment the monitor is known, it exists while empty, and nothing trims it. This
//!   is what makes `Alt+3` mean one place for the life of the process.
//! * **Above the tenth slot, a workspace lives while any of three things is true** - it
//!   has a *name*, it holds *windows*, or a viewport is *looking* at it - and dies when
//!   none is. Three things make such a tail: workspaces exiled by a monitor that went
//!   away while the ten were full, an index named by a seat from the persistent strip, and a config that declares
//!   more than [`SLOTS`] names for one monitor. The third reason to live is why an
//!   emptied workspace does not fall through the feet of the person standing on it.
//! * **The workspace owns its strip's scroll offset and its focused window; the
//!   monitor owns the extent** (CONTEXT.md). That pairing - and nothing else - is what
//!   makes returning to a workspace show it exactly as it was left. There is no third
//!   entity called a viewport to keep in step.
//!
//! Numbering is **per monitor**: the lists are keyed by monitor and never consulted
//! across the key, so nothing that happens on one monitor can renumber another.
//!
//! The floating layer is here too, as the one place in the whole program where the
//! model *stores* a window's geometry instead of computing it: a hidden workspace
//! parks its floats as dead as its columns, and on return there is nothing to
//! recompute the rectangle from. **The model is a courier here, not an author** - it
//! writes down what was there and puts back what it wrote (CONTEXT.md).

use std::collections::BTreeMap;

use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::column::Column;
use crate::model::column;

/// **How many workspaces a monitor has.** Ten, because ten is how many digit chords
/// there are: `src/model/input.rs` has been binding `Alt+1`..`Alt+0` to
/// `FocusWorkspace(0..9)` since ticket 33, and until
/// `docs/decisions/0003-ten-workspaces-to-a-monitor.md` the model refused nine of them.
///
/// **`input.rs` deliberately does not read this constant.** The two tens are the same
/// number for different reasons - ten slots here, ten digit keys there - and coupling
/// them would break whichever one moved first.
pub const SLOTS: usize = 10;

/// One workspace: a strip, the half of the viewport the workspace owns, and a
/// floating layer.
#[derive(Debug, Default)]
pub(crate) struct Workspace {
    /// From config only (ticket 33). A name is the first of the three reasons to
    /// live, and it is the reason a named workspace exists while empty - a window
    /// rule saying "open the browser on `web`" needs `web` to be there *before* the
    /// window is. Re-dealt whole when an Apply changes the `[[workspace]]` records
    /// (`Layout::configure`); nothing else renames it.
    pub(crate) name: Option<String>,
    pub(crate) strip: Vec<Column>,
    /// Where this workspace's viewport sits on its strip. The workspace's half.
    pub(crate) offset: f64,
    /// The window focus returns to. The workspace's half, again - which is why a
    /// workspace comes back with the same column active, not merely the same scroll.
    pub(crate) focused: Option<WindowId>,
    /// The floating layer, as **stored rectangles**. See the module doc: this map is
    /// the model's single piece of remembered geometry.
    pub(crate) floats: BTreeMap<WindowId, Rect>,
    /// Set only while this workspace is **in exile**: the monitor it belongs to and
    /// **which of that monitor's slots it left**, neither being where it is currently
    /// sitting. A monitor disappearing is a workspace move (CONTEXT.md), and this tag is
    /// the whole of "and back to its own slot when it returns".
    ///
    /// The slot is half the tag because the slots are fixed (ADR 0003). Without it a
    /// returning monitor's workspaces are laid out from the top, so a window that was on
    /// the fifth slot comes back on the first - and the whole point of ten fixed slots is
    /// that the fifth stays the fifth. All of this tag's logic lives in
    /// [`crate::model::resync`].
    pub(crate) origin: Option<(MonitorId, usize)>,
}

impl Workspace {
    /// Nothing on the strip and nothing floating. A named workspace can be empty for its
    /// whole life; an unnamed one among the ten can be empty for its whole life too.
    pub(crate) fn is_empty(&self) -> bool {
        self.strip.is_empty() && self.floats.is_empty()
    }
}

/// Every monitor's ordered vertical list, plus which one each viewport is looking at.
#[derive(Debug, Default)]
pub(crate) struct Workspaces {
    lists: BTreeMap<MonitorId, Vec<Workspace>>,
    active: BTreeMap<MonitorId, usize>,
    /// **Where this monitor's viewport was looking before it was looking here.** The one
    /// thing `focus-workspace-previous` needs and the only thing that cannot be derived:
    /// every other fact about a workspace is written on the workspace, and "the one
    /// before" is a fact about the *viewport*.
    ///
    /// An index, not a workspace: a list that shrank under it answers nothing, which is
    /// exactly the silent refusal an out-of-range index gets everywhere else.
    previous: BTreeMap<MonitorId, usize>,
    /// **Where each monitor was last seen**, gone ones included. The one fact that lets
    /// [`crate::model::resync`] recognise a monitor that came back under a new handle.
    bounds: BTreeMap<MonitorId, Rect>,
    /// **Each monitor's last Monitor key**, next to its last bounds: the better witness
    /// that a newcomer is a vanished monitor. Keyless monitors have no entry.
    keys: BTreeMap<MonitorId, String>,
    /// Handles renamed since the layout last asked ([`Workspaces::take_renames`]): the
    /// per-monitor state that lives outside this struct follows the same renames.
    renamed: Vec<(MonitorId, MonitorId)>,
}

impl Workspaces {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Every monitor the model has ever put a workspace on. Used where *all* strips
    /// must be walked - a window can die on a workspace nobody is looking at.
    pub(crate) fn monitor_ids(&self) -> Vec<MonitorId> {
        self.lists.keys().copied().collect()
    }

    pub(crate) fn list(&self, m: MonitorId) -> &[Workspace] {
        self.lists.get(&m).map_or(&[], |l| l.as_slice())
    }

    /// The monitor's list, brought into existence with its [`SLOTS`] empty workspaces if
    /// this is the first time the monitor is mentioned.
    pub(crate) fn list_mut(&mut self, m: MonitorId) -> &mut Vec<Workspace> {
        self.lists
            .entry(m)
            .or_insert_with(|| (0..SLOTS).map(|_| Workspace::default()).collect())
    }

    /// **The workspace of that name, and the monitor it is on** - both halves, because
    /// named workspaces are laid out per monitor at startup, so a name answers with a
    /// place and not merely with an index (an index alone would mean *this* monitor's
    /// third workspace, which is not what `web` means).
    ///
    /// Case-insensitively, exactly as `open-on-output` resolves a monitor's name: both
    /// strings were typed by the same person into the same file. `None` for a name
    /// nobody answers to - the caller steps the property over and says so, and never
    /// creates the workspace, because a name comes from config and from nowhere else.
    pub(crate) fn named(&self, name: &str) -> Option<(MonitorId, usize)> {
        self.lists.iter().find_map(|(m, list)| {
            let at = list.iter().position(|w| {
                w.name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(name))
            })?;
            Some((*m, at))
        })
    }

    /// Every label off, on every workspace of every monitor, exiles included - the first
    /// half of re-dealing the names when the `[[workspace]]` records change. Nothing else
    /// about a workspace is touched.
    pub(crate) fn unname_all(&mut self) {
        for w in self.lists.values_mut().flatten() {
            w.name = None;
        }
    }

    pub(crate) fn active_index(&self, m: MonitorId) -> usize {
        self.active.get(&m).copied().unwrap_or(0)
    }

    /// Grow the list until index `idx` exists, and hand it back. The handoff of an
    /// intentional restart is the only caller that names an index nobody has created.
    pub(crate) fn ensure(&mut self, m: MonitorId, idx: usize) -> &mut Workspace {
        let list = self.list_mut(m);
        while list.len() <= idx {
            list.push(Workspace::default());
        }
        &mut list[idx]
    }

    pub(crate) fn active_workspace(&self, m: MonitorId) -> Option<&Workspace> {
        self.list(m).get(self.active_index(m))
    }

    pub(crate) fn active_mut(&mut self, m: MonitorId) -> &mut Workspace {
        let i = self.active_index(m);
        self.ensure(m, i)
    }

    /// The strip the monitor is showing. The one every piece of strip arithmetic in
    /// [`crate::model::layout`] means when it says "the strip".
    pub(crate) fn strip(&self, m: MonitorId) -> &[Column] {
        self.active_workspace(m).map_or(&[], |w| w.strip.as_slice())
    }

    pub(crate) fn strip_mut(&mut self, m: MonitorId) -> &mut Vec<Column> {
        &mut self.active_mut(m).strip
    }

    pub(crate) fn offset(&self, m: MonitorId) -> f64 {
        self.active_workspace(m).map_or(0.0, |w| w.offset)
    }

    pub(crate) fn add_offset_at(&mut self, m: MonitorId, idx: usize, by: f64) {
        self.ensure(m, idx).offset += by;
    }

    pub(crate) fn set_offset(&mut self, m: MonitorId, offset: f64) {
        self.active_mut(m).offset = offset;
    }

    /// Every workspace of every monitor, hidden ones included: its strip and its scroll together.
    pub(crate) fn all_mut(&mut self) -> impl Iterator<Item = &mut Workspace> {
        self.lists.values_mut().flat_map(|l| l.iter_mut())
    }

    /// Every strip of every workspace, hidden ones included. A window that dies while
    /// its workspace is hidden must leave no dead id behind in a column nobody sees.
    pub(crate) fn all_strips_mut(&mut self) -> impl Iterator<Item = &mut Vec<Column>> {
        self.lists
            .values_mut()
            .flat_map(|l| l.iter_mut().map(|w| &mut w.strip))
    }

    /// Is this window on any strip at all, on any workspace of any monitor?
    pub(crate) fn on_any_strip(&self, id: WindowId) -> bool {
        self.lists
            .values()
            .flatten()
            .any(|w| w.strip.iter().any(|c| c.windows.contains(&id)))
    }

    /// Everything the model must forget about one window that has left for good.
    pub(crate) fn forget(&mut self, id: WindowId) {
        for w in self.lists.values_mut().flatten() {
            w.floats.remove(&id);
            if w.focused == Some(id) {
                w.focused = None;
            }
        }
    }

    // ---------------------------------------------------------------------- migration

    /// The monitor's whole list, taken away. Used by [`crate::model::resync`] when the
    /// monitor is gone: nothing may lay out against a key that is not there.
    ///
    /// The **active index is deliberately left behind**. It costs nothing while there
    /// is no list to index, and a monitor that comes back then looks at the workspace
    /// it was looking at, with nothing to remember it by.
    pub(crate) fn take_list(&mut self, m: MonitorId) -> Vec<Workspace> {
        self.lists.remove(&m).unwrap_or_default()
    }

    /// Has the model ever put a list on, or seen, this monitor?
    pub(crate) fn knows(&self, m: MonitorId) -> bool {
        self.lists.contains_key(&m) || self.bounds.contains_key(&m)
    }

    pub(crate) fn saw(&mut self, m: MonitorId, at: Rect, key: Option<&str>) {
        self.bounds.insert(m, at);
        match key {
            Some(k) => self.keys.insert(m, k.to_string()),
            None => self.keys.remove(&m),
        };
    }

    pub(crate) fn key_of(&self, m: MonitorId) -> Option<&str> {
        self.keys.get(&m).map(String::as_str)
    }

    /// The monitor last seen carrying that Monitor key (exact, case-insensitive, trimmed)
    /// that `absent` says is not here now.
    pub(crate) fn last_seen_as(
        &self,
        key: &str,
        absent: impl Fn(MonitorId) -> bool,
    ) -> Option<MonitorId> {
        self.keys
            .iter()
            .find(|(m, k)| crate::model::config::same_key(k, key) && absent(**m))
            .map(|(m, _)| *m)
    }

    /// A monitor last seen at exactly `at` that `absent` says is not here now.
    pub(crate) fn last_seen_at(
        &self,
        at: Rect,
        absent: impl Fn(MonitorId) -> bool,
    ) -> Option<MonitorId> {
        self.bounds
            .iter()
            .find(|(m, b)| **b == at && absent(**m))
            .map(|(m, _)| *m)
    }

    /// **The same monitor under a new id.** Its list, its viewport, its memory of the
    /// previous workspace, and every exile tagged with it - slots unchanged, so nothing is
    /// renumbered. `to` is a newcomer and holds nothing yet.
    /// The renames [`Workspaces::rename`] made since the last call, oldest first.
    pub(crate) fn take_renames(&mut self) -> Vec<(MonitorId, MonitorId)> {
        std::mem::take(&mut self.renamed)
    }

    pub(crate) fn rename(&mut self, from: MonitorId, to: MonitorId) {
        self.renamed.push((from, to));
        self.bounds.remove(&from);
        self.keys.remove(&from);
        if let Some(l) = self.lists.remove(&from) {
            self.lists.insert(to, l);
        }
        if let Some(i) = self.active.remove(&from) {
            self.active.insert(to, i);
        }
        if let Some(i) = self.previous.remove(&from) {
            self.previous.insert(to, i);
        }
        for w in self.lists.values_mut().flatten() {
            if let Some((m, _)) = &mut w.origin {
                if *m == from {
                    *m = to;
                }
            }
        }
    }

    /// Take guests in: each one, whole and in the order they had, into the monitor's first
    /// **empty** slot among the ten, and into the tail only once the ten are full. An
    /// occupied slot is never touched, so migration renumbers nothing, and every guest is
    /// one `Alt+digit` away while its monitor is gone (the owner's call, after the tail
    /// grew an eleventh and a twelfth).
    ///
    /// The slot being **looked at** is not empty for this purpose - a guest must not land
    /// under the user's feet - and a slot holding another guest is not either. A guest
    /// with nothing on it and no name is dropped: there is nothing to keep, and its
    /// monitor gets a fresh empty slot back when it returns.
    pub(crate) fn absorb(&mut self, m: MonitorId, list: Vec<Workspace>) {
        let watched = self.active_index(m);
        // **`list_mut`, never `entry(m).or_default()`**: a monitor whose key is absent has
        // no ten yet, and guests pushed onto an empty `Vec` would *become* its ten.
        let own = self.list_mut(m);
        for w in list {
            if w.is_empty() && w.name.is_none() {
                continue;
            }
            let vacant = (0..SLOTS).find(|&i| {
                let at = &own[i];
                i != watched && at.is_empty() && at.name.is_none() && at.origin.is_none()
            });
            match vacant {
                Some(i) => own[i] = w,
                None => own.push(w),
            }
        }
    }

    /// **Every workspace back in the slot it left.** The counterpart of [`absorb`], for
    /// the return trip: `absorb` puts guests in a tail where order is all that can be
    /// preserved, and this puts them back where the slot number is what must be.
    ///
    /// [`Self::ensure`] brings the monitor's ten into being around them, so a monitor
    /// whose list was taken away whole gets its slots back here rather than from the next
    /// `normalize`.
    ///
    /// A slot that is **not** vacant takes the workspace into the tail instead of being
    /// overwritten. This is rare and **not proven impossible**, which is the honest
    /// version of what this comment used to claim: it said the case could not arise
    /// because a returning monitor's key was removed on the way out, and a review took
    /// that at its word and proposed deleting the branch. The claim was wrong twice over
    /// - the host monitor's own list can be absorbed onto the returning monitor in the
    /// same `Topology` (see `a_guest_gets_its_own_slot_back_even_when_its_host_moved_in_on_top_of_it`),
    /// and an exile whose remembered slot was itself in the tail can find that index
    /// taken. Overwriting would silently destroy a strip full of windows; the check is
    /// three lines.
    pub(crate) fn reinstate(&mut self, m: MonitorId, list: Vec<(usize, Workspace)>) {
        for (slot, w) in list {
            let vacant = self
                .lists
                .get(&m)
                .and_then(|l| l.get(slot))
                .is_none_or(|at| at.is_empty() && at.name.is_none());
            if vacant {
                *self.ensure(m, slot) = w;
            } else {
                self.absorb(m, vec![w]);
            }
        }
    }

    /// Every workspace in exile from `home`, taken back out of whatever list it landed
    /// in, **each with the slot it left**, in order, untagged. Searching *all* lists is
    /// not thoroughness for its own sake: the monitor that took the guests in can itself
    /// have disappeared since.
    pub(crate) fn take_exiles(&mut self, home: MonitorId) -> Vec<(usize, Workspace)> {
        let mut out = Vec::new();
        for list in self.lists.values_mut() {
            let mut i = 0;
            while i < list.len() {
                match list[i].origin {
                    Some((m, slot)) if m == home => {
                        // A guest among the host's ten leaves an empty slot behind, never
                        // a hole the slots below would slide up into.
                        let mut w = if i < SLOTS {
                            i += 1;
                            std::mem::take(&mut list[i - 1])
                        } else {
                            list.remove(i)
                        };
                        w.origin = None;
                        out.push((slot, w));
                    }
                    _ => i += 1,
                }
            }
        }
        out
    }

    // ------------------------------------------------------------- the floating layer

    /// Where this floating window lives, and whether its workspace is the one being
    /// shown. `None` means the window is not floating.
    pub(crate) fn float_seat(&self, id: WindowId) -> Option<(MonitorId, usize, bool)> {
        for (m, list) in &self.lists {
            for (i, w) in list.iter().enumerate() {
                if w.floats.contains_key(&id) {
                    return Some((*m, i, i == self.active_index(*m)));
                }
            }
        }
        None
    }

    /// Take the window into a workspace's floating layer, remembering the rectangle it
    /// was last seen at. The **only** geometry the model stores.
    ///
    /// `ws` is the workspace a seat named, and `None` is every other caller: a float
    /// joins the workspace the user is looking at unless the persistent strip says
    /// which one it was on before (ticket 35).
    pub(crate) fn add_float(
        &mut self,
        m: MonitorId,
        ws: Option<usize>,
        id: WindowId,
        rect: Rect,
    ) {
        match ws {
            Some(i) => self.ensure(m, i),
            None => self.active_mut(m),
        }
        .floats
        .insert(id, rect);
    }

    /// The rectangle a float is stored at, if the window is a float.
    pub(crate) fn float_rect(&self, id: WindowId) -> Option<Rect> {
        self.lists.values().flatten().find_map(|w| w.floats.get(&id).copied())
    }

    /// A float's rectangle moved and we wrote it down - **reality having moved it, or the
    /// resize gesture having authored it** (`Layout::resize_float`), which are the only
    /// two. Only ever called for a float whose workspace is on screen: a parked float's
    /// observed rectangle is the parking spot, and believing it would lose the geometry we
    /// are couriering.
    pub(crate) fn note_float(&mut self, id: WindowId, rect: Rect) {
        for w in self.lists.values_mut().flatten() {
            if let Some(r) = w.floats.get_mut(&id) {
                *r = rect;
                return;
            }
        }
    }

    /// **Sticky floats onto the workspace their monitor is showing.** A sticky float is
    /// still a member of exactly one floating layer - the one on screen - so the bar,
    /// overview, the seat and the courier all read it through the ordinary membership,
    /// and nothing anywhere learns a second kind of float. The rectangle travels as is:
    /// it is the same monitor, and a monitor that went away already had its workspaces'
    /// floats nudged onto the one they moved to (`resync`).
    pub(crate) fn gather_sticky(&mut self, sticky: impl Fn(WindowId) -> bool) {
        for (m, list) in self.lists.iter_mut() {
            let active = self.active.get(m).copied().unwrap_or(0);
            let mut carried = Vec::new();
            for (i, w) in list.iter_mut().enumerate() {
                if i == active {
                    continue;
                }
                let ids: Vec<WindowId> = w.floats.keys().copied().filter(|id| sticky(*id)).collect();
                for id in ids {
                    carried.extend(w.floats.remove_entry(&id));
                }
            }
            if let Some(shown) = list.get_mut(active) {
                shown.floats.extend(carried);
            }
        }
    }

    // ------------------------------------------------------------------ the invariant

    /// **The [`SLOTS`]-slots invariant**, restored for every monitor: the ten are all
    /// there, and nothing above them outstays its welcome.
    ///
    /// `prune` is false until the **first full observation** is over (ticket 35): the
    /// persistent strip's seats name workspaces by index, and deleting an as-yet-unfilled
    /// one would drop the very slot a seat is addressed against. That gate is also the
    /// one the seating itself closes on, so the tail may be trimmed at exactly the moment
    /// no seat may still be believed. Since ADR 0003 the gate governs **only the tail** -
    /// the ten are never trimmed, gate or no gate, which is why the fill below sits
    /// outside this branch.
    pub(crate) fn normalize(&mut self, prune: bool) {
        for (m, list) in self.lists.iter_mut() {
            let active = self.active.entry(*m).or_insert(0);
            if prune {
                // The index the viewport is on is read from a **snapshot**: comparing
                // against a counter that shifts as the list shrinks would judge later
                // workspaces against an index that has already moved, and could delete
                // the very workspace somebody is standing on.
                let watched = *active;
                let (mut i, mut kept, mut now) = (0usize, 0usize, 0usize);
                list.retain(|w| {
                    let here = i;
                    i += 1;
                    // **Being one of the ten is the first reason to live, and it needs
                    // no other.** Past them the old three decide, and `watched` still
                    // earns its place there: a viewport can be standing on the tail
                    // (`workspace-down` off the tenth slot, while exiles are parked
                    // below it), and the workspace under its feet must not be trimmed.
                    let live = here < SLOTS
                        || w.name.is_some()
                        || !w.is_empty()
                        || here == watched;
                    if live {
                        if here == watched {
                            now = kept;
                        }
                        kept += 1;
                    }
                    live
                });
                *active = now;
            }
            // **The ten, filled out.** Unconditional, and deliberately outside the
            // `prune` branch: the slots are not a consequence of the trim, so they
            // cannot wait for the trim's gate. This also subsumes the empty-list case
            // the old code guarded separately.
            while list.len() < SLOTS {
                list.push(Workspace::default());
            }
            *active = (*active).min(list.len() - 1);
        }
    }

    // -------------------------------------------------------------------- the actions

    /// The workspace one step up or down, or `None` at either end. "Down" runs out on
    /// the tenth slot, or on the end of the exile tail when there is one; the refusal is
    /// the same one the end of the strip gives, and there is no wrap. The code has always
    /// been bounded by the list's length and did not change with ADR 0003 - only what
    /// that length is did.
    pub(crate) fn neighbour(&self, m: MonitorId, down: bool) -> Option<usize> {
        let i = self.active_index(m);
        let next = if down { i + 1 } else { i.checked_sub(1)? };
        (next < self.list(m).len()).then_some(next)
    }

    /// Look at another workspace. Returns false when there is nothing that way, so the
    /// caller can decline to move a single window.
    pub(crate) fn switch(&mut self, m: MonitorId, down: bool) -> bool {
        match self.neighbour(m, down) {
            Some(i) => {
                self.look_at(m, i);
                true
            }
            None => false,
        }
    }

    pub(crate) fn set_active(&mut self, m: MonitorId, idx: usize) {
        self.ensure(m, idx);
        self.look_at(m, idx);
    }

    /// **The one place the viewport's index is written**, and therefore the one place
    /// the index it is leaving is written down. Looking at the workspace already being
    /// looked at is not a move and leaves the memory alone - otherwise "the previous
    /// one" would become "this one" the first time anything re-asserted the obvious.
    fn look_at(&mut self, m: MonitorId, idx: usize) {
        let here = self.active_index(m);
        if here != idx {
            self.previous.insert(m, here);
        }
        self.active.insert(m, idx);
    }

    /// The workspace this monitor was looking at before, if it is still there. `None`
    /// until the viewport has been moved once - and again if the list shrank under the
    /// remembered index, which is the same silent refusal every index out of range gets.
    pub(crate) fn previous(&self, m: MonitorId) -> Option<usize> {
        self.previous
            .get(&m)
            .copied()
            .filter(|i| *i < self.list(m).len() && *i != self.active_index(m))
    }

    /// Move one column - or just its focused window - from the active workspace of
    /// `from` onto workspace `to_ws` of `to_mon`. `at` is where on the destination strip
    /// it lands; `None` is the right-hand end, which is where every keyboard verb puts
    /// it. A drop by the mouse names the seam it fell into instead (ticket 27).
    ///
    /// Returns where the column landed and which windows travelled, so the caller can
    /// drop their height shares (a share dies with the membership of a column) and
    /// re-file which monitor they are on.
    pub(crate) fn transplant(
        &mut self,
        from: MonitorId,
        col_idx: usize,
        to_mon: MonitorId,
        to_ws: usize,
        whole_column: bool,
        at: Option<usize>,
    ) -> Option<(usize, Vec<WindowId>)> {
        let src = self.active_index(from);
        let mut lifted = false;
        let column = {
            let ws = self.lists.get_mut(&from)?.get_mut(src)?;
            let members = ws.strip.get(col_idx)?.windows.len();
            // A one-window column *is* the window's own column already, so "move the
            // window" and "move the column" are the same act there - no special case
            // with a different outcome, exactly as expel has none.
            if whole_column || members < 2 {
                lifted = true;
                ws.strip.remove(col_idx)
            } else {
                let c = &mut ws.strip[col_idx];
                let w = c.windows.remove(c.focus);
                c.focus = c.focus.min(c.windows.len() - 1);
                column::single(w)
            }
        };
        // The column left the very strip it is landing on, so every seam to the right of
        // where it stood was measured one column too far along. Nobody outside can fix
        // this: the seam is taken before the lift and the lift happens here.
        let shifts = lifted && from == to_mon && src == to_ws;
        let moved = column.windows.clone();
        let dest = self.ensure(to_mon, to_ws);
        let end = dest.strip.len();
        let at = match at {
            Some(i) if shifts && i > col_idx => (i - 1).min(end),
            Some(i) => i.min(end),
            None => end,
        };
        dest.strip.insert(at, column);
        dest.focused = moved.first().copied();
        Some((at, moved))
    }
}
