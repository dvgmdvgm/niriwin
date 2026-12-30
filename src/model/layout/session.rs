//! The overview session: the picture, the door in and out, and what a gesture inside
//! it does to the model.
//!
//! A move out of [`super`] and nothing more (ticket 07). Everything here is a method on
//! [`Layout`] and reads the same fields it always did; the split is for the reader, who
//! can now change the session without walking past the width arithmetic to reach it.
//!
//! The gesture machine itself is **not** here: it belongs to all three overlay surfaces,
//! not to this one, and it stays beside the dispatch it is driven from.

use crate::model::column::{self, Column};
use crate::model::events::{MonitorDesc, MouseButton, OverlaySurface, PointerInput, PointerPhase};
use crate::model::edge_scroll;
use crate::model::geom::Rect;
use crate::model::pointer;
use crate::model::predicate::Placement;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::{DragLevel, OverlayHint, PlacementIntent};
use crate::model::overview::{self, Aim, Carry, CarryTarget, DropTarget, Hand, StripHold};
use crate::model::strip::{self, positions};
use crate::model::tabbed;

use super::{Catch, DropPlace, Gesture, Layout, Newcomer};

/// The row a column drag's target names. A column drag resolves to seams only
/// (DEF-01) - `seam_for_column` never answers a merge, and neither does an origin,
/// which is always a `Seam` too - so this is never asked of the other two shapes.
fn seam_row(t: DropTarget) -> (MonitorId, usize) {
    match t {
        DropTarget::Seam { monitor, workspace, .. } => (monitor, workspace),
        _ => unreachable!("a column drag resolves to seams only (DEF-01)"),
    }
}

impl Layout {
    /// Whether the overview session is open. Read by the tray, by ticket 38's overlay,
    /// and by [`Layout::relayout`], which is what makes the session model-only.
    pub fn overview_open(&self) -> bool {
        self.overview.open
    }

    /// **The window a request to reality addresses while overview is up**: the framed one.
    /// Close and minimize strike "the window the person is looking at", which is Windows'
    /// foreground everywhere else - and inside overview the foreground is overview's own
    /// window, so the frame is what the person is looking at. `None` while overview is down.
    pub fn overview_target(&self) -> Option<WindowId> {
        if !self.overview.open {
            return None;
        }
        // With nothing focused the frame still stands on a column ([`Self::selection`]).
        self.focused.or_else(|| {
            let (mon, _, col) = self.selection()?;
            self.column_window(mon, col?)
        })
    }

    /// **Something is being carried over the picture** - a window or column in hand, or a
    /// content drag's load. The row and the canvas scroll under it frame by frame, so the
    /// shell runs its cadence for as long as this says so.
    pub fn overview_carrying(&self) -> bool {
        self.overview.open && (self.held().is_some() || self.content_drag_open())
    }

    /// **The toggle**, and the only door in or out. Overview is raised on *all monitors
    /// at once*, each showing its own workspaces: a throw onto a foreign monitor is not
    /// expressible otherwise, and a neighbouring screen left showing the strip would
    /// disagree with the picture the user is working in (issue 19).
    pub fn toggle_overview(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        self.as_seen.clear();
        self.insert_hint = None; // closing hides the hint; opening starts with none
        if self.overview.open {
            self.close_overview(at_ms)
        } else {
            self.open_overview()
        }
    }

    /// Entry costs nothing **on the desktop**: not one real window moves, and the
    /// columns of each viewport stay live exactly because they stay where they are.
    /// Overview arrives rather than appearing: the surface goes up at camera zoom 1 and
    /// carries one camera move to the session's zoom - the closing move backwards.
    fn open_overview(&mut self) -> Vec<PlacementIntent> {
        // A strip drop still flying lands first: its window must show.
        let mut out = self.settle_flight();
        self.overview.open = true;
        // A session that was closed mid-drag left its row scrolled. Nothing in hand
        // would ever decay it, so the next one would open on a strip standing somewhere
        // the user never put it (R-18).
        self.overview.pan = None;
        self.overview.lens = false;
        self.overview.scroll = None;
        self.overview.grab = None;
        self.overview.entry_focus = self.focused;
        self.overview.zoom = self.overview_zoom.max(self.zoom_floor());
        self.overview.from = self.pointer.cursor();
        self.overview.armed = false;
        self.overview.landing = None;
        self.overview.shown = None;
        self.overview.closing.clear();
        self.overview.passed_in.clear();
        out.extend(self.hand_over());
        for m in &self.monitors {
            out.extend(self.curtains.overview(m.id, true));
            let camera = overview::Camera { zoom: 1.0, shift: 0.0, pan: None, selected: None, ..self.overview_camera(m) };
            out.push(PlacementIntent::OverviewOpen { monitor: m.id, camera });
        }
        // **Behind overview there is no ring.** `relayout` says nothing at all while
        // the session is open, so the one pass that could put the ring out is this one.
        out.extend(self.decorations());
        out
    }

    /// **A window in the strip's hand passes into the session** (CONTEXT.md, *Hot corner*): the carry stops
    /// being the drag frame's and is overview's pointer's, as if it had been taken here. Its thumbnail is
    /// the window's size at the zoom of the monitor under the hand, held by the same grip; the target is
    /// kept. The real window stays hidden until the closing episode places it.
    fn hand_over(&mut self) -> Vec<PlacementIntent> {
        let at = self.pointer.cursor();
        if self.lift().is_none() {
            return self.hand_column(at);
        }
        let Some(c) = self.lift().filter(|c| !c.resizing && c.id().is_some()).cloned() else {
            return Vec::new();
        };
        let id = c.id().expect("filtered above");
        let mut out = Vec::new();
        // Pressed and not yet moved: lifted now, by the grip the press took.
        let c = if c.lifted || c.float {
            c
        } else {
            if self.column_of(id).is_none() {
                return out;
            }
            let origin = self.lift_off(id);
            out.push(PlacementIntent::DragOpacity { id, level: DragLevel::Hidden });
            Carry { lifted: true, origin, ..c }
        };
        // A float leaves its layer, as one lifted in overview does, and remembers it for a put-back.
        let back = if c.float {
            let Some((monitor, workspace, _)) = self.workspaces.float_seat(id) else {
                return out;
            };
            self.workspaces.ensure(monitor, workspace).floats.remove(&id);
            out.push(PlacementIntent::DragOpacity { id, level: DragLevel::Hidden });
            Some((monitor, workspace, c.frame))
        } else {
            None
        };
        let Some(m) = crate::model::pointer::monitor_at(&self.monitors, at).and_then(|id| self.monitor(id)) else {
            return out;
        };
        let zoom = self.overview_camera(m).zoom.max(overview::zoom_min(self.overview_area(m).h));
        let (w, h) = (c.frame.w * zoom, c.frame.h * zoom);
        let tile = Rect::new(at.0 - c.grip.0 * w, at.1 - c.grip.1 * h, w, h);
        self.carry = Some(c.pass_in(tile, back));
        self.overview.passed_in.push(id);
        self.overview.at = at;
        self.seam = None;
        out.extend(self.window_hint(at));
        out
    }

    /// **A column dragged by its tab strip passes into the session** as overview's own column carry: its
    /// thumbnail is the one a lift by its plate would give, held by the press point's share of the live
    /// column. Closing puts the column back in its seam, and the strip's drag goes on.
    fn hand_column(&mut self, at: (f64, f64)) -> Vec<PlacementIntent> {
        let Some(g) = self.gesture.filter(|g| g.surface == OverlaySurface::TabStrip && g.holding && !g.spent) else {
            return Vec::new();
        };
        let Some((monitor, col)) = self.pressed_column(Some(g)) else {
            return Vec::new();
        };
        let workspace = self.workspaces.active_index(monitor);
        let Some(m) = self.monitor(monitor) else {
            return Vec::new();
        };
        let widths = self.actual_widths(monitor, m);
        let xs = positions(&widths, self.gap(m));
        let strip = self.workspaces.strip(monitor);
        let (Some(x), Some(w), Some(c)) = (xs.get(col), widths.get(col), strip.get(col)) else {
            return Vec::new();
        };
        let area = self.column_area(m, self.area(m), tabbed::stacked(c));
        let live = strip::column_rect(*x, *w, self.workspaces.offset(monitor), area);
        self.overview.at = at;
        self.overview_pick_up_column(monitor, workspace, col, (0.0, 0.0));
        let grip = (live.grip_of(g.at).0, live.fractions_of(g.at).1);
        let Some(c) = self.carry.as_mut().filter(|c| c.is_column()) else {
            return Vec::new();
        };
        (c.grip, c.from_strip) = (grip, Some(StripHold { frame: live, grip }));
        self.seam = None;
        self.aim_hint(at)
    }

    /// **Exit: one episode, one foreground.** Everything the user changed inside lands
    /// in the single relayout below - the target differ has been silent since the
    /// session opened, so what it writes now is exactly the net result. The foreground
    /// follows only if the model's focus actually moved, which is what makes entering
    /// and leaving without changes free.
    pub(super) fn close_overview(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        if !self.overview.open {
            return Vec::new();
        }
        // A flight under way lands first, so the closing placement leaves nothing hidden.
        self.flight = None; // overview's flight hid no real window: nothing to tell it
        let mut handback = Vec::new();
        let mut reseam = false;
        let mut rehint = None;
        // A window or column still in hand is not lost: the gesture ends where it began.
        // A carry the strip handed over goes back to the strip, still in hand; overview's own is put back.
        if let Some(c) = self.carry.as_mut().filter(|c| c.in_overview && c.from_strip.is_some() && !c.is_column()) {
            let (id, frame) = (c.id(), c.from_strip.map(|h| h.frame));
            // A float goes back on its layer, its own real window again; a lifted tiled one stays hidden.
            let back = c.pass_out();
            self.overview.passed_in.retain(|i| Some(*i) != id);
            self.insert_hint = None;
            if let (Some(id), Some((monitor, workspace, rect))) = (id, back) {
                self.workspaces.add_float(monitor, Some(workspace), id, rect);
                let level = if self.carry.as_ref().is_some_and(|c| c.target == CarryTarget::Strip || self.cued(c)) { DragLevel::Hidden } else { DragLevel::Normal };
                handback.push(PlacementIntent::DragOpacity { id, level });
            }
            rehint = id.zip(frame);
        } else if let Some(held) = self.take_held() {
            let origin = held.origin;
            // A column the tab strip handed over goes on being that strip's drag, seam and all.
            reseam = held.is_column() && self.gesture.is_some_and(|g| g.surface == OverlaySurface::TabStrip && g.holding);
            self.place_held(held, origin, None);
        }
        // And the press ends with the session it was made in. The overlay is about to
        // go, so the release will never arrive.
        if self.gesture.is_some_and(|g| g.surface == OverlaySurface::Overview) {
            self.gesture = None;
        }
        self.overview.open = false;
        self.overview.pan = None;
        // A button pan's release lands on a closed session and is dropped: end it here,
        // or the hot corner stays silenced by a press that is long over.
        self.overview.button_pan = None;
        self.overview.lens = false;
        self.settle_canvas();
        self.overview.grab = None;
        // A workspace switched inside the session left its motive standing, and the
        // return flight is the overview's, not a workspace's.
        self.motion = Default::default();
        // The picture as it stands *now*, which is the picture the overlay is drawing:
        // the stand-ins start where the user last saw the tiles and not where they were
        // when the session opened. Taken before the relayout below, which is the moment
        // the model stops agreeing with the overlay.
        let mut out = Vec::new();
        self.overview.landing = None;
        out.extend(self.land_view(None));
        for m in &self.monitors {
            out.extend(self.curtains.overview(m.id, false));
            self.overview.closing.insert(m.id, false);
            let camera = overview::Camera { zoom: 1.0, shift: 0.0, pan: None, selected: None, ..self.overview_camera(m) };
            out.push(PlacementIntent::OverviewClose { monitor: m.id, camera });
        }
        // The real windows are placed under the surface while it travels.
        out.extend(self.relayout(at_ms));
        // The strip's hint goes back with a window handed back; `decorations` publishes it.
        if let Some((id, frame)) = rehint {
            self.drag_hint(id, frame);
        }
        // A thumbnail in hand goes with the carry: closing removes it at once.
        out.extend(self.decorations());
        out.extend(handback);
        if reseam {
            out.extend(self.strip_drag(self.pointer.cursor()));
        }
        // The windows a strip carry handed over show now, placed.
        for id in std::mem::take(&mut self.overview.passed_in) {
            self.overview.late_ends.push(id);
            if self.managed.contains_key(&id) {
                out.push(PlacementIntent::DragOpacity { id, level: DragLevel::Normal });
            }
        }
        // The pins the drops owe, in this one episode; a window that died meanwhile is dropped.
        for (id, pinned) in std::mem::take(&mut self.overview.pins) {
            if self.managed.contains_key(&id) && self.pin_owed(id, pinned) {
                out.push(PlacementIntent::PinWindow { id, pinned });
            }
        }
        if let Some(id) = self
            .focused
            .filter(|id| Some(*id) != self.overview.entry_focus)
        {
            out.push(PlacementIntent::Focus { id });
        }
        let mut out = self.after_strikes(out, at_ms);
        // shortcut: any focus lost across the session counts as the foreground leaving
        // its monitor, so an entry focus on a monitor that stays shown is not told apart,
        // upgrade when a game on a shown monitor loses the foreground to a close.
        if self.focused.is_none() && self.overview.entry_focus.is_some() {
            out.insert(0, PlacementIntent::ForegroundToDesktop);
        }
        out
    }

    /// **The surface comes down** on a monitor once its camera has arrived and no curtain
    /// is still bringing the placement in: never earlier, which is the fix for the flash.
    pub(super) fn finish_closing(&mut self) -> Vec<PlacementIntent> {
        let curtains = &self.curtains;
        let done: Vec<MonitorId> =
            self.overview.closing.iter().filter(|(m, arrived)| **arrived && !curtains.is_up(**m)).map(|(m, _)| *m).collect();
        done.into_iter()
            .map(|monitor| {
                self.overview.closing.remove(&monitor);
                PlacementIntent::Overview { monitor, up: false }
            })
            .collect()
    }

    /// The lowest zoom any monitor allows: each monitor's picture clamps up to its own.
    fn zoom_floor(&self) -> f64 {
        let low = |m: &MonitorDesc| overview::zoom_min(self.overview_area(m).h);
        self.monitors.iter().map(low).fold(f64::INFINITY, f64::min).min(overview::ZOOM_CLOSE)
    }

    /// **One zoom of the canvas**, `notches` steps in (positive) or out. Zooming out of
    /// the strip is a way into overview, and a step in that reaches
    /// [`overview::ZOOM_CLOSE`] is the way back onto the strip, on what is framed. In
    /// between the zoom moves and the camera is republished, holding still the point
    /// under the pointer where it is on a monitor's canvas.
    pub(super) fn overview_zoom_by(&mut self, notches: f64, at_ms: u64) -> Vec<PlacementIntent> {
        if !self.overview.open {
            return if notches < 0.0 { self.open_overview() } else { Vec::new() };
        }
        let zoom = self.overview.zoom * overview::ZOOM_STEP.powf(notches);
        self.overview_zoom_to(zoom, None, false, at_ms)
    }

    /// **The canvas at `zoom`**: the strip's way back at [`overview::ZOOM_CLOSE`], else the camera
    /// republished. `bar` names the monitor whose zoom bar did it: its centre holds still, where
    /// every other route holds the pointer's point. `follow`: a dragged thumb, drawn 1:1 with no glide.
    pub(super) fn overview_zoom_to(&mut self, zoom: f64, bar: Option<MonitorId>, follow: bool, at_ms: u64) -> Vec<PlacementIntent> {
        if zoom >= overview::ZOOM_CLOSE {
            return self.close_overview(at_ms);
        }
        let from: Vec<_> = self.monitors.iter().map(|m| self.overview_camera(m)).collect();
        self.overview.zoom = zoom.max(self.zoom_floor());
        let cursor = self.pointer.cursor();
        let mut anchors = Vec::new();
        for (m, before) in self.monitors.clone().iter().zip(from) {
            let work = self.overview_area(m);
            let at = if bar == Some(m.id) {
                (work.x + work.w / 2.0, work.y + work.h / 2.0)
            } else if work.holds(cursor) {
                cursor
            } else {
                continue;
            };
            let held = self.overview_standing(m).refit(&before, self.overview.zoom, at);
            self.overview.scroll = Some(overview::Scroll { monitor: m.id, shift: held.shift, pull: 0.0, entered_ms: 0, ticked_ms: 0 });
            if let Some((workspace, offset)) = held.pan {
                self.set_pan(overview::Pan { monitor: m.id, workspace, offset, pull: 0.0, entered_ms: 0, ticked_ms: 0 }, true);
            }
            self.overview.caught = true;
            anchors.push((m.id, at));
        }
        self.recamera_at(&anchors, follow)
    }

    /// **The row pan is `p`.** A pan standing on another row is folded into that row's own scroll
    /// first - the picture is the same - so a takeover never drops a caught pan. `lens`: it is a
    /// zoom's, and stays the camera's alone.
    fn set_pan(&mut self, p: overview::Pan, lens: bool) {
        if let Some(old) = self.overview.pan.filter(|o| (o.monitor, o.workspace) != (p.monitor, p.workspace)) {
            self.workspaces.add_offset_at(old.monitor, old.workspace, old.offset / self.overview.zoom);
        }
        self.overview.pan = Some(p);
        self.overview.lens = lens;
    }

    /// A lifted window or column ends the drag pan of a row, but not a zoom's.
    fn clear_drag_pan(&mut self) {
        if !self.overview.lens {
            self.overview.pan = None;
        }
    }

    /// **Every monitor's zoom bar**, as the model publishes it: nothing while overview is down.
    pub fn overview_bars(&self) -> Vec<(MonitorId, overview::ZoomBar)> {
        if !self.overview.open {
            return Vec::new();
        }
        let bar = |m: &MonitorDesc| (m.id, overview::zoom_bar(self.overview_area(m), self.overview_camera(m).zoom));
        self.monitors.iter().map(bar).collect()
    }

    /// The zoom bar a point is on: its monitor, whether the point is on the thumb, and how far it
    /// is below the thumb's centre.
    pub(super) fn overview_bar_at(&self, at: (f64, f64)) -> Option<(MonitorId, Option<f64>)> {
        let (monitor, bar) = self.overview_bars().into_iter().find(|(_, b)| b.track.holds(at))?;
        Some((monitor, bar.thumb.holds(at).then(|| at.1 - (bar.thumb.y + bar.thumb.h / 2.0))))
    }

    /// The zoom of a thumb centred at `y` on `monitor`'s bar, published about that monitor's centre.
    pub(super) fn overview_bar_to(&mut self, monitor: MonitorId, y: f64, follow: bool, at_ms: u64) -> Vec<PlacementIntent> {
        let Some(m) = self.monitors.iter().find(|m| m.id == monitor) else {
            return Vec::new();
        };
        let zoom = overview::bar_zoom(self.overview_area(m), y);
        self.overview_zoom_to(zoom, Some(monitor), follow, at_ms)
    }

    /// **The projection under a camera the caller holds**: one monitor's rows, the strip's
    /// own layout read at whatever camera is asked (zoom 1 is the desktop itself). The
    /// relayout asks the same [`overview::Standing::rows`]; nothing else lays tiles out.
    pub fn project(&self, monitor: MonitorId, camera: &overview::Camera) -> Vec<overview::Row> {
        let Some(m) = self.monitors.iter().find(|m| m.id == monitor) else {
            return Vec::new();
        };
        self.overview_standing(m).rows(camera)
    }

    /// **The picture**, in screen coordinates, for ticket 38 to draw and for the drop
    /// rule to be resolved against - the same rectangles for both, so the overlay can
    /// never aim at something the model would resolve differently. What a carry has in hand
    /// is already out of its strip, so there is one picture and every question reads it.
    pub fn overview_rows(&self) -> Vec<overview::Row> {
        let mut out = Vec::new();
        for m in &self.monitors {
            let (standing, camera) = (self.overview_standing(m), self.overview_camera(m));
            out.extend(standing.rows(&camera));
        }
        out
    }

    /// **The standing pictures and their cameras**, one pair per monitor: what the shell
    /// keeps while overview is up and draws through each new camera.
    pub fn overview_standing_pictures(&self) -> Vec<(overview::Standing, overview::Camera)> {
        self.monitors.iter().map(|m| (self.overview_standing(m), self.overview_camera(m))).collect()
    }

    /// **The standing picture of one monitor**: one row per workspace, and a monitor
    /// always has its ten (`workspace::SLOTS`). It moves only with the layout.
    pub(super) fn overview_standing(&self, m: &MonitorDesc) -> overview::Standing {
        let list = self.workspaces.list(m.id);
        let spaces = list
            .iter()
            .map(|space| self.strip_columns(&space.strip, m))
            .collect();
        overview::Standing {
            monitor: m.id,
            work: self.overview_area(m),
            spaces,
            names: list.iter().map(|space| space.name.clone()).collect(),
            floats: list
                .iter()
                .map(|space| {
                    let mut fs: Vec<_> = space.floats.iter().map(|(id, r)| (*id, *r)).collect();
                    // The layer's focused float goes last: on top.
                    if let Some(i) = fs.iter().position(|(id, _)| Some(*id) == self.floating.focused_float()) {
                        let top = fs.remove(i);
                        fs.push(top);
                    }
                    fs
                })
                .collect(),
            hidden: self.flight.iter().filter(|_| self.overview.open).flat_map(|f| std::iter::once(f.id).chain(f.mates.iter().copied())).collect(),
        }
    }

    /// **The camera of one monitor**: the session's zoom (the configured one for a reader
    /// who asks while none is open), the shown workspace, every strip's own scroll, the
    /// pan of a row and the keyboard's frame.
    pub(super) fn overview_camera(&self, m: &MonitorDesc) -> overview::Camera {
        let list = self.workspaces.list(m.id);
        overview::Camera {
            zoom: if self.overview.open { self.overview.zoom } else { self.overview_zoom },
            shown: self.workspaces.active_index(m.id),
            shift: self.overview.scroll.filter(|c| c.monitor == m.id).map_or(0.0, |c| c.shift),
            offsets: list.iter().map(|space| space.offset).collect(),
            pan: self.overview.pan.filter(|p| p.monitor == m.id).map(|p| (p.workspace, p.offset)),
            selected: self
                .selection()
                .filter(|(mon, ..)| *mon == m.id)
                .map(|(_, ws, col)| (ws, col)),
        }
    }

    /// **Only the camera moved** (scroll, pan, zoom): one `OverviewCamera` per monitor, and
    /// the bar beside it as [`Self::repicture`] does.
    pub(super) fn recamera(&mut self) -> Vec<PlacementIntent> {
        self.recamera_at(&[], false)
    }

    /// [`Self::recamera`], naming the screen point a zoom held still on some monitors.
    fn recamera_at(&mut self, anchors: &[(MonitorId, (f64, f64))], follow: bool) -> Vec<PlacementIntent> {
        if !self.overview.open {
            return Vec::new();
        }
        let mut out: Vec<PlacementIntent> = self
            .monitors
            .iter()
            .map(|m| PlacementIntent::OverviewCamera { monitor: m.id, camera: self.overview_camera(m),
                anchor: anchors.iter().find(|a| a.0 == m.id).map(|a| a.1),
                follow,
            })
            .collect();
        out.extend(self.bar_snapshot());
        out
    }

    /// **Where the keyboard is**, as overview frames it: the shown workspace of the
    /// monitor the verbs address, and the focused column on it. The same two answers
    /// `act` reaches - the focused window's column, or with none the active monitor - so
    /// the frame is always on what the next keystroke will touch. Nothing while a load is
    /// in hand: the pointer is then the one aiming.
    pub(super) fn selection(&self) -> Option<(MonitorId, usize, Option<usize>)> {
        if self.held().is_some() {
            return None;
        }
        self.frame_position()
    }

    /// Where the keyboard's frame stands, drawn or not: the arrows walk it with a load in hand too.
    pub(super) fn frame_position(&self) -> Option<(MonitorId, usize, Option<usize>)> {
        let mon = match self.focused.and_then(|f| self.column_of(f)) {
            Some((m, _)) => m,
            None => self.action_monitor()?,
        };
        let col = self.focus_position().filter(|(m, _)| *m == mon).map(|(_, i)| i);
        Some((mon, self.workspaces.active_index(mon), col))
    }

    /// **Redraw the picture, because the model moved under it.** Silent unless a session
    /// is open, and then one `up: true` per monitor - the overlay reads the rows afresh
    /// on every raise, so re-raising *is* the redraw and there is no second path.
    ///
    /// The one caller is a window that vanished. Everything else that changes the picture
    /// inside a session is a gesture, and the overlay redraws itself after those; a
    /// window dying is the only mutation the user did not make, and [`Layout::relayout`]
    /// says nothing at all while overview is up - so without this the picture would keep
    /// a tile for a window that is gone until the session was reopened.
    ///
    /// **The bar is redrawn beside it**, from the same model: the relayout that publishes
    /// it is silent while the session is up, and a bar still showing the workspace the
    /// session opened on would disagree with the frame. The snapshot is memoised, so a
    /// redraw that changed nothing the bar shows says nothing to it.
    pub(super) fn repicture(&mut self) -> Vec<PlacementIntent> {
        if !self.overview.open {
            return Vec::new();
        }
        let mut out: Vec<PlacementIntent> = self
            .monitors
            .iter()
            .map(|m| PlacementIntent::Overview {
                monitor: m.id,
                up: true,
            })
            .collect();
        out.extend(self.bar_snapshot());
        out
    }

    /// **The user took a window.** A *window*, never a column: a column has nothing on
    /// screen to take hold of until a tab bar exists, and moving a column is a keyboard
    /// action (issue 19).
    ///
    /// The lift happens now, so the picture shows the window out of its column and its
    /// workspace possibly empty. The workspace list does **not** rearrange for that -
    /// see [`Layout::relayout`] - so the emptied row stays a visible, droppable target
    /// until the gesture ends.
    pub(super) fn overview_pick_up(&mut self, id: WindowId, press: (f64, f64), target: CarryTarget) {
        if !self.overview.open || self.carry.is_some() {
            return;
        }
        if let Some((monitor, workspace, _)) = self.workspaces.float_seat(id) {
            return self.overview_pick_up_float(id, (monitor, workspace), press, target);
        }
        let Some((monitor, workspace, i)) = self.seat_of(id) else {
            return;
        };
        let tile = self
            .overview_rows()
            .iter()
            .flat_map(|r| r.columns.iter())
            .flat_map(|c| c.tiles.iter())
            .find(|t| t.id == id)
            .map_or(crate::model::geom::Rect::new(0.0, 0.0, 0.0, 0.0), |t| t.rect);
        let grip = if tile.w > 0.0 { tile.grip_of(press) } else { (0.5, 0.5) };
        let strip = &mut self.workspaces.ensure(monitor, workspace).strip;
        let Some(col) = strip.get_mut(i) else {
            return;
        };
        let solo = col.windows.len() == 1;
        let width = solo.then_some(col.width);
        // Spelled as a drop target so that abandoning is the ordinary placing path with
        // a different address, not a second mechanism. A window lifted out of a shared
        // column returns to its old slot in that column.
        let slot = col.windows.iter().position(|w| *w == id).unwrap_or(0);
        let origin = if solo {
            DropTarget::Seam {
                monitor,
                workspace,
                at: i,
            }
        } else {
            DropTarget::Merge {
                monitor,
                workspace,
                column: i,
                at: slot,
            }
        };
        col.windows.retain(|w| *w != id);
        col.focus = col.focus.min(col.windows.len().saturating_sub(1));
        if col.windows.is_empty() {
            strip.remove(i);
        }
        self.carry = Some(Carry { target, ..Carry::window(id, origin, width, grip, tile) });
        self.clear_drag_pan();
    }

    /// **The user took a float**: it leaves its workspace's floating layer (so its tile leaves the
    /// picture), held by the press point inside its tile, and remembers the layer and rectangle it
    /// came from for the put-back.
    fn overview_pick_up_float(&mut self, id: WindowId, seat: (MonitorId, usize), press: (f64, f64), target: CarryTarget) {
        let (monitor, workspace) = seat;
        // Held by the point of the whole window that was pressed, cut by the row's view or not.
        let tile = self.float_tile(id, monitor, workspace).map_or(Rect::new(0.0, 0.0, 0.0, 0.0), |t| t.full);
        let grip = if tile.w > 0.0 { tile.grip_of(press) } else { (0.5, 0.5) };
        let Some(rect) = self.workspaces.ensure(monitor, workspace).floats.remove(&id) else {
            return;
        };
        self.carry = Some(Carry::float(id, (monitor, workspace, rect), target, grip, tile));
        self.clear_drag_pan();
    }

    /// A float's tile on its own row, as the picture shows it now.
    fn float_tile(&self, id: WindowId, monitor: MonitorId, workspace: usize) -> Option<overview::Tile> {
        let m = self.monitor(monitor)?;
        self.overview_standing(m).row(&self.overview_camera(m), workspace)?.floats.into_iter().find(|t| t.id == id)
    }

    /// **The user took a column**, by its plate - the handle `docs/decisions/0002`
    /// gives it. Mirrors [`Self::overview_pick_up`] exactly: refuses if something is
    /// already in hand, and the column leaves its strip, so the picture shows the gap
    /// (R-06).
    pub(super) fn overview_pick_up_column(
        &mut self,
        monitor: MonitorId,
        workspace: usize,
        at: usize,
        press: (f64, f64),
    ) {
        if !self.overview.open || self.carry.is_some() {
            return;
        }
        // The picture of its visible windows, read off the row as it stands now: its box on screen is
        // what the thumbnail is sized from and shrinks from, and each window's place in it a fraction.
        let tiles = self
            .overview_rows()
            .into_iter()
            .find(|r| r.monitor == monitor && r.workspace == workspace)
            .and_then(|r| r.columns.into_iter().nth(at))
            .map(|c| c.tiles)
            .unwrap_or_default();
        let Some(first) = tiles.first().map(|t| t.rect) else {
            return;
        };
        let frame = tiles.iter().map(|t| t.rect).fold(first, Rect::union);
        let parts = tiles
            .iter()
            .map(|t| {
                let (x, y) = frame.fractions_of((t.rect.x, t.rect.y));
                (t.id, Rect::new(x, y, t.rect.w / frame.w.max(1.0), t.rect.h / frame.h.max(1.0)))
            })
            .collect();
        let strip = &mut self.workspaces.ensure(monitor, workspace).strip;
        if at >= strip.len() {
            return;
        }
        let column = strip.remove(at);
        let origin = DropTarget::Seam { monitor, workspace, at };
        // The plate stands above the picture: the press keeps its place relative to it, so the picture
        // shrinks about the press point and does not jump to the cursor (y may be below 0).
        let grip = (frame.grip_of(press).0, frame.fractions_of(press).1);
        self.carry = Some(Carry::column(column, origin, grip, frame, parts));
        self.clear_drag_pan();
    }

    /// **The whole rule for where a held column would land**, in one place: [`overview::row_at`]
    /// chooses the row - a pointer in no row aims at the origin (R-09) - and
    /// [`overview::seam_for_column`] chooses the index inside it. The new answer is
    /// accepted only if there was none yet, the aimed-at row changed, or the wanted
    /// left edge has drifted [`overview::HOLD_PX`] from where the standing seam is
    /// **actually drawn right now** (R-08); the row-change reset is what stops a
    /// threshold earned in one row from blocking entry into the next.
    ///
    /// **Measured along the strip, not across the screen.** A version that compared the
    /// cursor's own screen x to where it was when the seam was accepted would freeze
    /// the answer through an edge-pan: a pan happens precisely when the cursor is
    /// still, so a screen-space counter never advances while the candidates slide
    /// underneath. Re-reading the standing seam's edge off the current picture, every
    /// time, is what makes the threshold see a pan and an ordinary drag alike.
    pub(super) fn overview_aim(&mut self, at: (f64, f64)) -> DropTarget {
        let Some(Carry { hand: Hand::Column { .. }, origin, grip, frame, .. }) = self.held() else {
            return DropTarget::Nowhere;
        };
        let (origin, grip, frame) = (*origin, *grip, *frame);
        let rows = self.overview_rows();
        // **The edge the user can see**: the thumbnail is held by its grip at the pointer, so its drawn
        // left edge is a grip's share of its width to the left of it (R-14a, map decision 16).
        let want_left = at.0 - grip.0 * self.thumb_size(frame).0;
        let candidate = overview::row_at(&rows, at)
            .and_then(|(monitor, workspace)| {
                overview::seam_for_column(&rows, monitor, workspace, want_left)
                    .map(|idx| DropTarget::Seam { monitor, workspace, at: idx })
            })
            .unwrap_or(origin);
        // Where the column stands **along the strip** rather than across the screen:
        // the row's own scroll is part of it, so a row panning under a motionless
        // pointer earns a new answer exactly as a moving pointer does.
        let along = want_left
            + overview::row_at(&rows, at)
                .and_then(|(m, w)| rows.iter().find(|r| r.monitor == m && r.workspace == w))
                .map_or(0.0, |r| r.pan);
        let aim = self.held().and_then(|c| c.aim);
        let accept = match aim {
            // A seam already answered, and the pointer still over its row: it holds
            // until the column has travelled HOLD_PX **since that answer was given**.
            Some(prev) if seam_row(prev.target) == seam_row(candidate) => {
                (along - prev.since).abs() > overview::HOLD_PX
            }
            // Nothing answered yet, or the pointer has entered another row - which
            // answers at once, so a threshold earned in one row never holds the door
            // of the next (R-08).
            _ => true,
        };
        let Some(c) = self.held_mut() else {
            return DropTarget::Nowhere;
        };
        if accept {
            c.aim = Some(Aim { target: candidate, since: along });
        }
        c.aim.expect("just set, if it was not already").target
    }

    /// **The pointer moved, so re-read how hard it is pulling the row it is over.**
    /// Entering a band starts the pause; leaving one stops the pull but keeps whatever
    /// the row has already given up, because snapping back mid-drag would move the
    /// target out from under the cursor.
    pub(super) fn overview_pan_moved(&mut self, at: (f64, f64), at_ms: u64) {
        self.overview.at = at;
        if self.held().is_none() && !self.load_in_overview() {
            return;
        }
        self.overview_scroll_moved(at, at_ms);
        let rows = self.overview_rows();
        let bounds = |r: &overview::Row| self.monitor(r.monitor).map(|m| self.overview_bounds(m));
        let pull_of = |r: &overview::Row| bounds(r).map_or(0.0, |b| overview::pan_pull(r, b, at, self.edge_view.band));
        let Some(row) = rows.iter().find(|r| pull_of(r) != 0.0) else {
            if let Some(p) = self.overview.pan.as_mut() {
                p.pull = 0.0;
            }
            return;
        };
        let pull = pull_of(row);
        match self.overview.pan.as_mut() {
            // Still the same row and still in a band: only the strength changes, and
            // the pause is not restarted - it was already waited out.
            Some(p) if p.monitor == row.monitor && p.workspace == row.workspace => {
                if p.pull == 0.0 {
                    p.entered_ms = at_ms;
                    p.ticked_ms = at_ms;
                }
                p.pull = pull;
            }
            _ => {
                self.set_pan(
                    overview::Pan {
                        monitor: row.monitor,
                        workspace: row.workspace,
                        offset: 0.0,
                        pull,
                        entered_ms: at_ms,
                        ticked_ms: at_ms,
                    },
                    false,
                )
            }
        }
    }

    /// **One frame of the scroll** (R-18). Silent unless a column is in hand, the
    /// pointer is in a band, and the pause has been waited out - so a tick outside a
    /// drag moves nothing at all.
    ///
    /// The seam is answered again afterwards, because the candidates have moved even
    /// though the pointer has not: that is exactly why R-08's threshold is measured
    /// along the strip and not across the screen.
    pub(super) fn overview_pan_tick(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        if let Some(out) = self.overview_touch_tick(at_ms) {
            return out;
        }
        let load = self.load_in_overview();
        if self.held().is_none() && !load {
            return Vec::new();
        }
        let carried = self.overview_scroll_tick(at_ms);
        if !self.overview_row_tick(at_ms) && !carried {
            return Vec::new();
        }
        let at = self.overview.at;
        // A load aims nothing: the tile under it moved, so the landing hold re-reads.
        let mut out = if load {
            self.overview_clock(at_ms)
        } else {
            self.aim_hint(at)
        };
        // The scroll moved the camera and nothing else: a frame of it is not a new picture.
        out.extend(self.recamera());
        out
    }

    /// A content-drag load is being carried over the overview picture.
    fn load_in_overview(&self) -> bool {
        self.overview.open && self.content_drag_open()
    }

    /// What the carry in hand aims at, at `at`, and the hint it shows: a column is aimed at a seam
    /// (`overview_aim` first, so the hint reads that answer), a window at whatever its target says.
    pub(super) fn aim_hint(&mut self, at: (f64, f64)) -> Vec<PlacementIntent> {
        if self.held().is_some_and(Carry::is_column) {
            self.overview_aim(at);
            self.column_hint()
        } else {
            self.window_hint(at)
        }
    }

    /// The insert hint a window drag shows: the new-column bar or the join bar the drop would make.
    /// Empty when it is the one already published: a hint is a function of the target, not of the pointer.
    pub(super) fn window_hint(&mut self, at: (f64, f64)) -> Vec<PlacementIntent> {
        let rows = self.overview_rows();
        let target = self.aim_window(&rows, at);
        // A float aimed at a layer has no slot to promise; a strip window flipped there keeps its hint.
        let aimed_at_layer = self.held().is_some_and(|c| c.back.is_some() && c.target.floating());
        self.publish_hint(if aimed_at_layer { DropTarget::Nowhere } else { target })
    }

    /// **The one answer** the window marker and the drop both read: the shared drop rule on the
    /// rows, the pointer, and the place last held (kept in `aim`, which a window carry does not
    /// otherwise use). Outside every row there is no place to hold.
    fn aim_window(&mut self, rows: &[overview::Row], at: (f64, f64)) -> DropTarget {
        let held = self.held().and_then(|c| c.aim).map(|a| a.target);
        let target = overview::aim_window(rows, at, held);
        if let Some(c) = self.held_mut() {
            c.hold(target);
        }
        target
    }

    /// The same hint for a column in hand: the seam its aim last accepted.
    pub(super) fn column_hint(&mut self) -> Vec<PlacementIntent> {
        let target = self.held().and_then(|c| c.aim).map_or(DropTarget::Nowhere, |a| a.target);
        self.publish_hint(target)
    }

    /// **Overview's insert hint, published**: the strip's own seam or join for `target`, seen through
    /// the camera of the row it is on, and put out by the overlay family's one publisher (which stays
    /// silent when the hint is the one already out).
    fn publish_hint(&mut self, target: DropTarget) -> Vec<PlacementIntent> {
        self.insert_hint = self.overview_hint(target);
        self.decorations()
    }

    fn overview_hint(&self, target: DropTarget) -> Option<(MonitorId, OverlayHint)> {
        let monitor = target.monitor()?;
        let m = self.monitor(monitor)?;
        let camera = self.overview_camera(m);
        let newcomer = match &self.held()?.hand {
            Hand::Window { id, .. } => Newcomer::Window(*id),
            Hand::Column { column, .. } => Newcomer::Column(column),
        };
        let place = self.hint_place(monitor, newcomer, target, 0.0, &camera)?;
        let (DropPlace::Seam { hint, .. } | DropPlace::Join { hint, .. }) = place;
        Some((monitor, hint))
    }

    /// The top and bottom bands, read as [`Self::overview_pan_moved`] reads the sides.
    /// The monitor is the one whose overview rectangle holds the pointer.
    fn overview_scroll_moved(&mut self, at: (f64, f64), at_ms: u64) {
        let band = self.edge_workspace.band;
        let rows = self.overview_rows();
        let hit = self.monitors.iter().find(|m| self.overview_bounds(m).holds(at)).map(|m| {
            let strip = rows.iter().find(|r| r.monitor == m.id).map_or((0.0, 0.0), |r| (r.view.x, r.view.right()));
            (m.id, overview::scroll_pull(self.overview_bounds(m), strip, at, band))
        });
        let Some((monitor, pull)) = hit.filter(|(_, p)| *p != 0.0) else {
            if let Some(c) = self.overview.scroll.as_mut() {
                c.pull = 0.0;
            }
            return;
        };
        match self.overview.scroll.as_mut() {
            Some(c) if c.monitor == monitor => {
                if c.pull == 0.0 {
                    c.entered_ms = at_ms;
                    c.ticked_ms = at_ms;
                }
                c.pull = pull;
            }
            _ => {
                self.overview.scroll = Some(overview::Scroll {
                    monitor,
                    shift: 0.0,
                    pull,
                    entered_ms: at_ms,
                    ticked_ms: at_ms,
                })
            }
        }
    }

    /// What a canvas scroll on this monitor moves by: the pixel pitch between two
    /// workspaces, and the lowest and highest `shift` (first and last workspace).
    fn canvas_span(&self, monitor: MonitorId) -> Option<(f64, f64, f64)> {
        let rows: Vec<_> = self.overview_rows().into_iter().filter(|r| r.monitor == monitor).collect();
        let (a, b) = (rows.first()?, rows.get(1)?);
        let shown = self.workspaces.active_index(monitor) as f64;
        Some((b.view.y - a.view.y, -shown, rows.len() as f64 - 1.0 - shown))
    }

    /// One frame of the canvas scroll; whether it moved. Clamped to the first and last
    /// workspace, at the row pan's pause and speed.
    fn overview_scroll_tick(&mut self, at_ms: u64) -> bool {
        let Some(c) = self.overview.scroll else {
            return false;
        };
        let waited = at_ms.saturating_sub(c.entered_ms) >= self.edge_workspace.delay_ms;
        let dt = at_ms.saturating_sub(c.ticked_ms) as f64 / 1000.0;
        if let Some(q) = self.overview.scroll.as_mut() {
            q.ticked_ms = at_ms;
        }
        if c.pull == 0.0 || !waited {
            return false;
        }
        let Some((_, lo, hi)) = self.canvas_span(c.monitor) else {
            return false;
        };
        // One workspace per second at niri's full push; the configured top speed scales it.
        let per_s = self.edge_workspace.max_speed / edge_scroll::WORKSPACE.max_speed;
        let shift = (c.shift + c.pull * per_s * dt).clamp(lo, hi);
        let moved = (shift - c.shift).abs() > f64::EPSILON;
        if let Some(q) = self.overview.scroll.as_mut() {
            q.shift = shift;
        }
        moved
    }

    /// **Grab-to-pan**: a press on bare space that has travelled `from` -> `to`. The first
    /// move past [`DRAG_PX`] locks the axis to the dominant one; after that the picture
    /// follows the pointer 1:1 on that axis only. Sideways moves the row under the press
    /// (clamped to its strip), vertically the canvas.
    pub(super) fn overview_grab_moved(&mut self, from: (f64, f64), to: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        self.overview.track.push(at_ms, to);
        if self.overview.grab.is_none() {
            if dx.abs() < super::DRAG_PX && dy.abs() < super::DRAG_PX {
                return Vec::new();
            }
            let rows = self.overview_rows();
            let hit = overview::row_at(&rows, from).or_else(|| {
                self.monitors.iter().find(|m| self.overview_area(m).holds(from)).map(|m| (m.id, 0))
            });
            let Some((monitor, workspace)) = hit else {
                return Vec::new();
            };
            let axis = if dx.abs() >= dy.abs() { overview::Axis::Horizontal } else { overview::Axis::Vertical };
            self.overview.grab = Some((axis, monitor, workspace));
            self.overview.base = (
                self.overview.scroll.filter(|c| c.monitor == monitor).map_or(0.0, |c| c.shift),
                self.overview.pan.filter(|p| (p.monitor, p.workspace) == (monitor, workspace)).map_or(0.0, |p| p.offset),
            );
        }
        let Some((axis, monitor, workspace)) = self.overview.grab else {
            return Vec::new();
        };
        if axis == overview::Axis::Horizontal {
            let rows: Vec<_> = self.overview_rows().into_iter().filter(|r| r.monitor == monitor).collect();
            let Some(r) = rows.iter().find(|r| r.workspace == workspace) else {
                return Vec::new();
            };
            let (lo, hi) = overview::pan_span(r);
            let offset = (self.overview.base.1 - dx).clamp(lo, hi);
            self.set_pan(overview::Pan { monitor, workspace, offset, pull: 0.0, entered_ms: 0, ticked_ms: 0 }, false);
        } else if let Some((pitch, lo, hi)) = self.canvas_span(monitor) {
            let shift = (self.overview.base.0 - dy / pitch).clamp(lo, hi);
            self.overview.scroll = Some(overview::Scroll { monitor, shift, pull: 0.0, entered_ms: 0, ticked_ms: 0 });
        }
        // Under the hand: drawn where the camera says, nothing springing after it.
        self.recamera_at(&[], true)
    }

    /// **The right button, or `Mod` + middle** (niri): a pan that owns the press, over a window
    /// too. The right pans the row under it sideways from the first pixel; the middle waits for
    /// 8 px to name the axis. Both end as a grab does, and neither is ever a click or a lift.
    pub(super) fn overview_button_pan(&mut self, button: MouseButton, phase: PointerPhase, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        const MIDDLE_LOCK_PX: f64 = 8.0;
        // The right button with a window in hand flips whether the drop floats it (niri).
        if button == MouseButton::Right && phase == PointerPhase::Down {
            if self.held_mut().is_some_and(|c| c.flip().is_some()) {
                return self.window_hint(self.overview.at);
            }
        }
        // The middle button with a window in hand aims the drop at sticky; a column ignores it.
        if button == MouseButton::Middle && phase == PointerPhase::Down && self.held().is_some() {
            if !self.rule_sticky(self.held().and_then(Carry::id)) {
                self.held_mut().and_then(Carry::pin);
            }
            // The hint follows the target: aimed at a layer there is none, at the strip it is back.
            return if self.held().is_some_and(Carry::is_column) { self.decorations() } else { self.window_hint(self.overview.at) };
        }
        // Before the lift a press only sets the target; the lift starts with it.
        if phase == PointerPhase::Down && button != MouseButton::Left && self.held().is_none() {
            if let Some(Gesture { surface: OverlaySurface::Overview, payload: Catch::Window(id), .. }) = self.gesture {
                let ruled = self.rule_sticky(Some(id));
                if let Some(g) = self.gesture.as_mut() {
                    match button {
                        MouseButton::Right => g.target = g.target.flipped(),
                        _ if !ruled => g.target = g.target.pinned(),
                        _ => {}
                    }
                }
                return Vec::new();
            }
        }
        if !self.overview.open || button == MouseButton::Left || self.gesture.is_some() {
            return Vec::new();
        }
        match (phase, self.overview.button_pan) {
            (PointerPhase::Down, None) => {
                let right = button == MouseButton::Right;
                if right {
                    let Some((monitor, workspace)) = overview::row_at(&self.overview_rows(), at) else {
                        return Vec::new();
                    };
                    self.overview.grab = Some((overview::Axis::Horizontal, monitor, workspace));
                    self.overview.base = (
                        self.overview.scroll.filter(|c| c.monitor == monitor).map_or(0.0, |c| c.shift),
                        self.overview.pan.filter(|p| (p.monitor, p.workspace) == (monitor, workspace)).map_or(0.0, |p| p.offset),
                    );
                }
                self.overview.caught = false;
                self.overview.track.clear();
                self.overview.track.push(at_ms, at);
                self.overview.button_pan = Some((button, at));
                Vec::new()
            }
            (PointerPhase::Moved, Some((held, from))) => {
                let right = held == MouseButton::Right;
                let waiting = self.overview.grab.is_none();
                if waiting && !right && (at.0 - from.0).abs().max((at.1 - from.1).abs()) <= MIDDLE_LOCK_PX {
                    return Vec::new();
                }
                self.overview_grab_moved(from, at, at_ms)
            }
            (PointerPhase::Up, Some(_)) => {
                self.overview.button_pan = None;
                self.overview_grab_end(at_ms)
            }
            _ => Vec::new(),
        }
    }

    /// Where a wheel notch is about to move the picture: `(monitor, vertical, position in px)` of the
    /// canvas (shown workspace) or of the shown row's first column. `None` for what is no notch.
    pub(super) fn wheel_stand(&self, input: PointerInput) -> Option<(MonitorId, bool, f64)> {
        let PointerInput::Wheel { horizontal, delta, shift: false } = input else {
            return None;
        };
        if !pointer::is_discrete(delta) {
            return None;
        }
        let monitor = pointer::monitor_at(&self.monitors, self.pointer.aim())?;
        let shown = self.workspaces.active_index(monitor);
        let at = if horizontal {
            let rows = self.overview_rows();
            rows.iter().find(|r| r.monitor == monitor && r.workspace == shown)?.columns.first()?.rect.x
        } else {
            self.canvas_span(monitor)?.0 * shown as f64
        };
        Some((monitor, !horizontal, at))
    }

    /// The notch moved the rest; the picture is still where it stood: that is the throw to glide
    /// (no speed of its own - the shell keeps the speed of a glide already running).
    pub(super) fn wheel_throw(&self, (monitor, vertical, was): (MonitorId, bool, f64)) -> Option<PlacementIntent> {
        let shown = self.workspaces.active_index(monitor);
        let (workspace, pitch, residual) = if vertical {
            let pitch = self.canvas_span(monitor)?.0;
            (0, pitch, was - pitch * shown as f64)
        } else {
            let rows = self.overview_rows();
            let now = rows.iter().find(|r| r.monitor == monitor && r.workspace == shown)?.columns.first()?.rect.x;
            (shown, 1.0, now - was)
        };
        (residual.abs() > f64::EPSILON)
            .then_some(PlacementIntent::OverviewThrow { monitor, throw: overview::Throw { vertical, workspace, pitch, residual, velocity: 0.0, retarget: true } })
    }

    /// **A precision touchpad follows 1:1**, on the axis its first delta names: the finger's travel
    /// is a virtual grab of the canvas (vertical) or of the row under the pointer (sideways),
    /// released by [`Self::overview_touch_tick`] when a frame passes with no input.
    pub(super) fn overview_touch(&mut self, delta: i32, horizontal: bool, at_ms: u64) -> Vec<PlacementIntent> {
        let Some(monitor) = pointer::monitor_at(&self.monitors, self.pointer.aim()) else {
            return Vec::new();
        };
        let axis = if horizontal { overview::Axis::Horizontal } else { overview::Axis::Vertical };
        // One finger stroke is one axis: the other one's deltas are noise until it lifts.
        if self.overview.touch.is_some() && self.overview.grab.map(|g| g.0) != Some(axis) {
            return Vec::new();
        }
        let travelled = match self.overview.touch {
            Some((t, _)) => t,
            None => {
                let workspace = if horizontal {
                    overview::row_at(&self.overview_rows(), self.pointer.aim())
                        .filter(|(m, _)| *m == monitor)
                        .map_or_else(|| self.workspaces.active_index(monitor), |(_, w)| w)
                } else {
                    0
                };
                self.overview.caught = false;
                self.overview.grab = Some((axis, monitor, workspace));
                self.overview.base = (
                    self.overview.scroll.filter(|c| c.monitor == monitor).map_or(0.0, |c| c.shift),
                    self.overview.pan.filter(|p| (p.monitor, p.workspace) == (monitor, workspace)).map_or(0.0, |p| p.offset),
                );
                self.overview.track.clear();
                self.overview.track.push(at_ms, (0.0, 0.0));
                0.0
            }
        };
        let travel = travelled + f64::from(delta) * self.pointer.px_per_unit();
        self.overview.touch = Some((travel, at_ms));
        if horizontal {
            // Wheel right scrolls the strip left: the offset grows. The tracker reads a pointer's
            // travel, which runs the other way.
            self.overview.track.push(at_ms, (-travel, 0.0));
            let Some((_, _, workspace)) = self.overview.grab else {
                return Vec::new();
            };
            let rows: Vec<_> = self.overview_rows().into_iter().filter(|r| r.monitor == monitor).collect();
            let Some(r) = rows.iter().find(|r| r.workspace == workspace) else {
                return Vec::new();
            };
            let (lo, hi) = overview::pan_span(r);
            let offset = (self.overview.base.1 + travel).clamp(lo, hi);
            self.set_pan(overview::Pan { monitor, workspace, offset, pull: 0.0, entered_ms: 0, ticked_ms: 0 }, false);
        } else {
            let Some((pitch, lo, hi)) = self.canvas_span(monitor) else {
                return Vec::new();
            };
            // Wheel up is the earlier workspace, as a pointer dragged down is.
            self.overview.track.push(at_ms, (0.0, travel));
            let shift = (self.overview.base.0 - travel / pitch).clamp(lo, hi);
            self.overview.scroll = Some(overview::Scroll { monitor, shift, pull: 0.0, entered_ms: 0, ticked_ms: 0 });
        }
        self.recamera_at(&[], true)
    }

    /// A frame budget without finger input is the lift: the velocity tracker runs and the canvas
    /// is thrown to a snapped rest.
    pub(super) fn overview_touch_tick(&mut self, at_ms: u64) -> Option<Vec<PlacementIntent>> {
        let (_, last) = self.overview.touch?;
        (at_ms.saturating_sub(last) >= overview::TOUCH_QUIET_MS).then(|| {
            self.overview.touch = None;
            self.overview_grab_end(at_ms)
        })
    }

    /// The release of a grab-to-pan, or the press that caught a glide and went nowhere: the row
    /// rests (the pan folds into the workspace's own scroll), the canvas settles on a workspace.
    /// A real grab is thrown first; the shell is told how far short of the rest the picture still
    /// is and how fast it was going ([`overview::Throw`]), and glides it there.
    pub(super) fn overview_grab_end(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let grab = self.overview.grab.take();
        self.overview.caught = false;
        let (vx, vy) = self.overview.track.velocity(at_ms);
        self.overview.track.clear();
        let mut thrown = None;
        match grab {
            Some((overview::Axis::Horizontal, monitor, workspace)) => {
                let from = self.overview.pan.map_or(0.0, |p| p.offset);
                self.throw_row(monitor, workspace, -vx * overview::THROW_S);
                let to = self.overview.pan.map_or(0.0, |p| p.offset);
                let throw = overview::Throw { vertical: false, workspace, pitch: 1.0, residual: from - to, velocity: -vx, retarget: false };
                thrown = Some((monitor, throw));
            }
            Some((overview::Axis::Vertical, monitor, _)) => {
                let shown = self.workspaces.active_index(monitor) as f64;
                if let (Some((pitch, lo, hi)), Some(c)) = (self.canvas_span(monitor), self.overview.scroll.as_mut()) {
                    let from = c.shift;
                    c.shift = (c.shift - vy * overview::THROW_S / pitch).clamp(lo, hi);
                    let to = (shown + c.shift).round() - shown;
                    let throw = overview::Throw { vertical: true, workspace: 0, pitch, residual: (from - to) * pitch, velocity: -vy, retarget: false };
                    thrown = Some((monitor, throw));
                }
            }
            None => {}
        }
        // A zoom's pan is the camera's: only a row grab's folds into the strip's own scroll.
        if let Some(p) = self.overview.pan.filter(|_| !self.overview.lens) {
            self.overview.pan = None;
            self.workspaces.add_offset_at(p.monitor, p.workspace, p.offset / self.overview.zoom);
        }
        self.settle_canvas();
        let mut out = self.recamera();
        out.extend(thrown.map(|(monitor, throw)| PlacementIntent::OverviewThrow { monitor, throw }));
        out
    }

    /// **The shell took the picture over mid-glide**: its camera of that instant becomes the
    /// model's (the canvas and the row stand off any rest until the release settles them), so
    /// the grab, the wheel or the stopping press goes on from where the eye is.
    pub(super) fn overview_caught(&mut self, monitor: MonitorId, camera: &overview::Camera) -> Vec<PlacementIntent> {
        if !self.overview.open {
            return Vec::new();
        }
        // A zoom glide caught (its zoom is off the model's): the scale stands where the eye saw them,
        // and the pan it carried stays the camera's.
        let zooming = (camera.zoom - self.overview.zoom).abs() > 1e-9;
        self.overview.zoom = camera.zoom.max(self.zoom_floor());
        let scroll = |shift| overview::Scroll { monitor, shift, pull: 0.0, entered_ms: 0, ticked_ms: 0 };
        self.overview.scroll = if camera.shift != 0.0 { Some(scroll(camera.shift)) } else { self.overview.scroll.filter(|c| c.monitor != monitor) };
        if let Some((workspace, offset)) = camera.pan {
            self.set_pan(overview::Pan { monitor, workspace, offset, pull: 0.0, entered_ms: 0, ticked_ms: 0 }, zooming);
        }
        self.overview.caught = true;
        self.recamera()
    }

    /// A released row pan thrown `throw` px further: its offset moves to the nearest rest - a column
    /// aligned with the row's left edge, the strip's end, or home (no pan) - inside the strip's room.
    fn throw_row(&mut self, monitor: MonitorId, workspace: usize, throw: f64) {
        let Some(p) = self.overview.pan else {
            return;
        };
        let rows = self.overview_rows();
        let Some(r) = rows.iter().find(|r| r.monitor == monitor && r.workspace == workspace) else {
            return;
        };
        let (lo, hi) = overview::pan_span(r);
        let edges = r.columns.iter().map(|c| r.pan + c.rect.x - r.rect.x);
        let rest = edges.chain([0.0, hi]).map(|o| o.clamp(lo, hi));
        let want = p.offset + throw;
        if let Some(best) = rest.min_by(|a, b| (a - want).abs().total_cmp(&(b - want).abs())) {
            self.overview.pan = Some(overview::Pan { offset: best, ..p });
        }
    }

    /// The hand is empty: the canvas comes to rest on the nearest workspace.
    fn settle_canvas(&mut self) {
        if let Some(c) = self.overview.scroll.take() {
            let at = (self.workspaces.active_index(c.monitor) as f64 + c.shift).round();
            self.look_at_workspace(c.monitor, at.max(0.0) as usize);
        }
    }

    /// One frame of the row pan; whether it moved.
    fn overview_row_tick(&mut self, at_ms: u64) -> bool {
        let Some(p) = self.overview.pan else {
            return false;
        };
        let waited = at_ms.saturating_sub(p.entered_ms) >= self.edge_view.delay_ms;
        if p.pull == 0.0 || !waited {
            if let Some(q) = self.overview.pan.as_mut() {
                q.ticked_ms = at_ms;
            }
            return false;
        }
        let dt = at_ms.saturating_sub(p.ticked_ms) as f64 / 1000.0;
        let rows = self.overview_rows();
        let row = rows
            .iter()
            .find(|r| r.monitor == p.monitor && r.workspace == p.workspace);
        let room = row.map_or(0.0, overview::pan_room);
        // Leftwards as far as the strip's own beginning: a row stands at its
        // workspace's scroll now, so there can be columns off its left edge too.
        let left = row.map_or(0.0, overview::pan_room_left);
        // niri divides the row's speed by the zoom it is drawn at.
        let zoom = self.monitor(p.monitor).map_or(1.0, |m| {
            self.overview_camera(m).zoom.max(overview::zoom_min(self.overview_area(m).h))
        });
        let step = (p.pull * self.edge_view.max_speed / zoom * dt).clamp(-left, room.max(0.0));
        let offset = p.offset + step;
        let moved = (offset - p.offset).abs() > f64::EPSILON;
        if let Some(q) = self.overview.pan.as_mut() {
            q.offset = offset;
            q.ticked_ms = at_ms;
        }
        moved
    }

    /// **`Esc` while something is in hand** (R-12): put it back where it was lifted
    /// from, through the same placing path a drop or a closed session uses - not a
    /// second undo - and leave the session open, unlike a close.
    pub(super) fn overview_cancel(&mut self) -> Vec<PlacementIntent> {
        let Some(held) = self.take_held() else {
            return Vec::new();
        };
        let origin = held.origin;
        let ids = held.flight_ids();
        self.place_held(held, origin, None);
        self.clear_drag_pan();
        self.settle_canvas();
        self.begin_overview_flight(ids);
        self.repicture()
    }

    /// **The drop.** The target is resolved from geometry alone; a drop that landed on
    /// nothing puts the window back where it was lifted from.
    ///
    /// Returns nothing, always: while overview is up the model mutates and the desktop
    /// does not. The workspace list may rearrange from here on, the gesture being over.
    pub(super) fn overview_drop(&mut self, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        // A window is aimed by the one drop rule at the release point, with the place last held; a
        // column lands wherever `overview_aim` last accepted (R-07/R-08), falling back
        // to its own origin if the drag never moved it - a drop that landed nowhere
        // puts it back where it was lifted from (R-11).
        //
        // Resolved **while still held**: the picture the user aimed at keeps the emptied
        // row at its height, and that row folds up the moment the hand is empty.
        let mut landed = Some(at);
        let window = match self.held() {
            None => return Vec::new(),
            Some(held) => (!held.is_column()).then_some(held.origin),
        };
        let target = match window {
            Some(origin) => {
                let rows = self.overview_rows();
                // A handed-over window released on a zoom bar is released over nothing.
                let on_bar = self.held_from_strip().is_some()
                    && self.monitors.iter().any(|m| overview::bar_track(self.overview_area(m)).holds(at));
                match if on_bar { DropTarget::Nowhere } else { self.aim_window(&rows, at) } {
                    DropTarget::Nowhere => {
                        landed = None;
                        origin
                    }
                    t => t,
                }
            }
            None => {
                landed = None;
                let held = self.held().expect("checked above");
                held.aim.map_or(held.origin, |a| a.target)
            }
        };
        let Some(held) = self.take_held() else {
            return Vec::new();
        };
        // A float drop fades out with the thumbnail; any other window's thumbnail flies to its tile.
        let flies = (!(held.target.floating() && landed.is_some())).then(|| held.flight_ids());
        self.place_held(held, target, landed);
        self.clear_drag_pan();
        self.settle_canvas();
        // The widths the strips will have once overview closes, before the follow measures them.
        self.width_when_alone();
        // **The strip follows what was dropped**, as it follows every focus move: the
        // row stands at its workspace's own scroll, and a column dropped past the
        // screen's edge would leave the frame off it. Only the shown workspace - the
        // one `follow` scrolls; another keeps the scroll it was left at.
        if let DropTarget::Seam { monitor, workspace, .. } | DropTarget::Merge { monitor, workspace, .. } = target {
            if workspace == self.workspaces.active_index(monitor) {
                if let Some((m, i)) = self.focus_position().filter(|(m, _)| *m == monitor) {
                    self.follow(m, i);
                }
            }
        }
        if let Some(ids) = flies {
            self.begin_overview_flight(ids);
        }
        // No strike pass: a drop is a model mutation and a relayout, which on its own
        // never strikes - and this one is behind an open overview, where the relayout
        // returns nothing at all. See [`Layout::after_strikes`].
        self.relayout(at_ms)
    }

    /// **The pointer, resolved into a landing.** The overlay was published these very
    /// rectangles, so the tile under the finger and the window the model lands on come
    /// out of one computation and can never disagree.
    ///
    /// A click on nothing closes with no changes at all.
    pub(super) fn overview_click(&mut self, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        if !self.overview.open {
            return Vec::new();
        }
        let rows = self.overview_rows();
        match overview::row_at(&rows, at) {
            Some((mon, ws)) => {
                // A click on a plate lands where a click on that column's own tile
                // lands (R-05): its focused window, never the bare workspace.
                let window = overview::window_at(&rows, at).or_else(|| {
                    let (_, _, i) = overview::plate_at(&rows, at)?;
                    rows.iter()
                        .find(|r| r.monitor == mon && r.workspace == ws)?
                        .columns
                        .get(i)?
                        .head
                });
                self.land(mon, ws, window, at_ms)
            }
            None => self.close_overview(at_ms),
        }
    }

    /// A point on a row of the overview picture, in the monitor's own coordinates: the row's view is
    /// the monitor's overview area scaled by the canvas zoom.
    fn row_to_monitor(&self, monitor: MonitorId, workspace: usize, at: (f64, f64)) -> (f64, f64) {
        let (Some(m), Some(row)) = (
            self.monitor(monitor),
            self.overview_rows().into_iter().find(|r| r.monitor == monitor && r.workspace == workspace),
        ) else {
            return at;
        };
        let area = self.overview_area(m);
        let z = row.view.h / area.h.max(1.0);
        // A drop is taken on all of `row.rect`, past the scaled copy too: the float stays on the monitor.
        let work = m.work_area;
        ((area.x + (at.0 - row.view.x) / z).clamp(work.x, work.right()), (area.y + (at.1 - row.view.y) / z).clamp(work.y, work.bottom()))
    }

    /// A window or a column, put where the drop rule said. A window's two shapes are
    /// the two insertions the strip already has: a new column of its own, or
    /// [`column::merge`] - the one path a window joins a column by (ticket 29), not a
    /// second copy of it. A column drag resolves to seams only (DEF-01), so its one
    /// shape is the same insertion a window's `Seam` arm already does, whole rather
    /// than of one window.
    /// `drop` is the pointer of a drop that landed on a row; only then does a float land at it.
    fn place_held(&mut self, held: Carry, target: DropTarget, drop: Option<(f64, f64)>) {
        // A float put back (no drop point) returns to its layer at its rectangle, and owes no pin.
        if let (Some((monitor, workspace, rect)), None, Some(id)) = (held.back, drop, held.id()) {
            self.workspaces.add_float(monitor, Some(workspace), id, rect);
            self.overview.pins.remove(&id);
            return;
        }
        let (monitor, workspace) = match target {
            DropTarget::Seam {
                monitor, workspace, ..
            }
            | DropTarget::Merge {
                monitor, workspace, ..
            } => (monitor, workspace),
            DropTarget::Nowhere => return,
        };
        let (floating, grip) = (held.target.floating(), held.grip);
        match held.hand {
            Hand::Window { id, width } => {
                // The same two lines the keyboard's move-to-monitor writes: a fixed
                // height share dies with the window's membership of a column, and the
                // monitor a window is on is what its next column is sorted against.
                self.forget_share(id);
                // The landing's own target is the pin owed; a put-back (no drop point) owes none.
                if drop.is_some() {
                    self.overview.pins.insert(id, held.target == CarryTarget::Sticky);
                } else {
                    self.overview.pins.remove(&id);
                }
                if let Some(rec) = self.managed.get_mut(&id) {
                    rec.monitor = monitor;
                }
                if let (true, Some(drop)) = (floating, drop) {
                    // The user's own gesture: it outranks rules, as the keyboard toggle does.
                    self.intake.set_manual(id, Some(Placement::Floating));
                    // Sticky shows on every workspace: it lands on the row's monitor's shown one.
                    let sticky = held.target == CarryTarget::Sticky;
                    let lands_on = if sticky { self.workspaces.active_index(monitor) } else { workspace };
                    // The drop point back through the row's camera onto its monitor (map decision 10).
                    let place = self.row_to_monitor(monitor, workspace, drop);
                    match held.back {
                        // A float keeps its own size and moves its stored entry; the entry point that refuses
                        // a window already in a layer is not reused, and nothing it writes is.
                        Some((_, _, was)) => {
                            let rect = Rect::held_at(place, grip, (was.w, was.h));
                            let rect = self.monitor(monitor).map_or(rect, |m| rect.nudged_into(m.work_area));
                            self.workspaces.add_float(monitor, Some(lands_on), id, rect);
                            self.seeded_floats.insert(id);
                        }
                        // A strip window flipped onto the layer gets the floating size.
                        None => {
                            self.float_window(id, Some(lands_on), (None, None));
                            self.land_float(id, place, grip);
                        }
                    }
                    self.floating.note_focus(Some(id));
                    self.focused = Some(id);
                    return;
                }
                let default = self.new_column_width(monitor);
                let strip = &mut self.workspaces.ensure(monitor, workspace).strip;
                match target {
                    DropTarget::Seam { at, .. } => {
                        let mut col = column::single(id);
                        col.width = width.unwrap_or(default);
                        let at = at.min(strip.len());
                        strip.insert(at, col);
                    }
                    DropTarget::Merge { column, at, .. } => {
                        column::merge_at(strip, column, at, id);
                    }
                    DropTarget::Nowhere => {}
                }
                // Focus follows what it moved, the way every other move in the model
                // does. The *real* foreground does not - that happens once, when
                // overview closes.
                self.focused = Some(id);
            }
            Hand::Column { column, .. } => {
                // A column that crossed a monitor is a set of windows that each crossed
                // it: the same two lines above, for every member and not just one.
                for id in &column.windows {
                    self.forget_share(*id);
                    if let Some(rec) = self.managed.get_mut(id) {
                        rec.monitor = monitor;
                    }
                }
                let strip = &mut self.workspaces.ensure(monitor, workspace).strip;
                // A column resolves to seams only (DEF-01), and `Nowhere` was turned
                // into the origin above. Naming the far end here rather than the panic
                // this cannot reach: a wrong slot is a column the user can drag back,
                // and there is no reading of this arm under which losing one is better.
                let at = match target {
                    DropTarget::Seam { at, .. } => at,
                    DropTarget::Merge { .. } | DropTarget::Nowhere => strip.len(),
                };
                let at = at.min(strip.len());
                self.focused = column.windows.get(column.focus).copied();
                strip.insert(at, column);
            }
        }
    }

    /// One strip, as the overview picture needs it: every column's place and actual
    /// width, and every window's top and height inside it. The same arithmetic the
    /// relayout lays the real strip out with - the picture is the model, drawn small.
    pub(super) fn strip_columns(
        &self,
        strip: &[Column],
        m: &MonitorDesc,
    ) -> Vec<overview::StripColumn> {
        // **Tiles are the real windows' own geometry**, so that at camera zoom 1 they
        // coincide with the rectangles placed. The canvas is the whole monitor, the layout
        // area is smaller by the taskbar: `(dx, dy)` is where the latter sits in the former.
        let (area, canvas) = (self.area(m), self.overview_area(m));
        let (dx, dy) = (area.x - canvas.x, area.y - canvas.y);
        let widths = self.column_widths(strip, m);
        let xs = positions(&widths, self.gap(m));
        strip
            .iter()
            .enumerate()
            .map(|(i, c)| {
                // A fullscreen column's tile is the monitor's full height, as `relayout` places it.
                let fs = c.fullscreen.is_some();
                let by = m.bounds.y - canvas.y;
                overview::StripColumn {
                x: xs[i] + dx,
                w: widths[i],
                // Tabbed or not in one number: the picture below shows one window for a
                // tabbed column however deep it is, and this is what says how deep.
                tabs: if c.tabbed { c.windows.len() } else { 0 },
                head: c.windows.get(c.focus).copied(),
                name: c.name.clone(),
                windows: {
                    // The strip's own answer (`relayout`): under the tab strip's band, laid up
                    // by the column's vertical offset, each window at the share it is asked
                    // for. A tabbed column reports only its visible tab, the one on the desktop.
                    let carea = self.column_area(m, area, tabbed::stacked(c));
                    let plan = tabbed::plan(c, &self.height_inputs(c), carea.h);
                    let v_offset = column::offset(&plan, c.focus, carea.h);
                    let at = |j: usize, id: &WindowId| {
                        (*id, dy + carea.y - area.y + plan.top_of(j) - v_offset, plan.requests[j])
                    };
                    match c.tabbed {
                        _ if fs => c.windows.get(c.focus).map(|id| (*id, by, m.bounds.h)).into_iter().collect(),
                        true => c.windows.get(c.focus).map(|id| at(c.focus, id)).into_iter().collect(),
                        false => c.windows.iter().enumerate().map(|(j, id)| at(j, id)).collect(),
                    }
                },
            }
            })
            .collect()
    }
}
