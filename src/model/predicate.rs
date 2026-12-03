//! The two predicates, and the diagnostics that make a refusal explainable.
//!
//! Both are **pure stateless functions over a [`WindowAttrs`] record**. They are
//! re-evaluated on every event about a window and on every rescan; a "no" is never
//! cached anywhere, which is exactly what catches the splash that later became a
//! main window, and the window that lost `WS_THICKFRAME` by going fullscreen.
//!
//! Settled by issue `08-managed-window-predicate.md` and acceptance-tested against
//! the 512-window dump captured there (`tests/predicate_dump.rs`).
//!
//! Deliberately absent, forever: size filters, empty-title filters, shell class-name
//! lists **of the program's own invention**. A minimized window stays `WS_VISIBLE` at
//! ~146x24 and any size filter would throw it away.
//!
//! Since issue 20 there are refusals and placements here that are *not* facts of the
//! window: the **predicate properties** a person wrote in a window rule. They do not
//! weaken the paragraph above - nothing in this file decides by class, executable or
//! title on its own initiative, and [`WindowAttrs::identity`] is never read here. The
//! rules' verdict arrives at [`Intake::observe`] as a value the caller computed from the
//! file the person wrote, and "refusing to manage a window is a rule's to say"
//! (CONTEXT.md, *Predicate property*). Like every tier it is recomputed in full on every
//! observation and cached nowhere.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;

use crate::model::attrs::{
    WindowAttrs, WS_CAPTION, WS_CHILD, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_THICKFRAME,
};
use crate::model::ids::WindowId;
use crate::model::rules::{Applied, Latch};

/// Why a window is observed but not managed. One reason per refusal - the *first*
/// tier that fired, because the tiers are ordered by cost and stop on first hit.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum RefusalReason {
    /// **The user's own rule said so** (issue 20) - the one refusal in the list that is
    /// a policy rather than a fact or an impossibility, and the only one a person can
    /// author. It is checked before every tier because it is cheaper than all of them
    /// and because "did my rule catch it?" is the question a person is asking when they
    /// read the refusal dump.
    ExcludedByRule,
    /// A property could not be read. Refuse rather than guess.
    Unreadable,
    NotAWindow,
    ShellWindow,
    ChildWindow,
    ToolWindow,
    NoActivate,
    OwnedNoCaption,
    NotVisible,
    Cloaked,
    /// The target is elevated and we are not. Kept distinct from resistance on
    /// purpose: "it is elevated" must never read as "it is fighting us".
    Elevated,
}

impl RefusalReason {
    /// Stable short name, used in the log and in the refusal dump.
    pub fn as_str(self) -> &'static str {
        match self {
            RefusalReason::ExcludedByRule => "excluded-by-rule",
            RefusalReason::Unreadable => "unreadable",
            RefusalReason::NotAWindow => "not-a-window",
            RefusalReason::ShellWindow => "shell-window",
            RefusalReason::ChildWindow => "WS_CHILD",
            RefusalReason::ToolWindow => "WS_EX_TOOLWINDOW",
            RefusalReason::NoActivate => "WS_EX_NOACTIVATE",
            RefusalReason::OwnedNoCaption => "owned-no-caption",
            RefusalReason::NotVisible => "not-visible",
            RefusalReason::Cloaked => "cloaked",
            RefusalReason::Elevated => "elevated",
        }
    }
}

impl std::fmt::Display for RefusalReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where a managed window goes. Not a state of the window - a decision of the model.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Placement {
    Column,
    Floating,
}

impl Placement {
    pub fn as_str(self) -> &'static str {
        match self {
            Placement::Column => "column",
            Placement::Floating => "floating",
        }
    }
}

impl std::fmt::Display for Placement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Selection predicate: `observed -> managed`.
///
/// Tiers ordered by cost, refusing on the first hit. Tier 1a/1b read the window's own
/// memory, tier 2 is cross-process, tier 3 opens the process. Any unreadable property
/// refuses outright.
pub fn select(a: &WindowAttrs) -> Result<(), RefusalReason> {
    if !a.readable {
        return Err(RefusalReason::Unreadable);
    }

    // tier 1a - existence and ownership
    if !a.is_window {
        return Err(RefusalReason::NotAWindow);
    }
    // A `CoreWindow` reaches the top level only as shell UI - Start, Search, the taskbar's
    // jump lists; an app's own sits as a child inside its `ApplicationFrameWindow`.
    if a.is_shell_window || a.identity.class.as_deref() == Some("Windows.UI.Core.CoreWindow") {
        return Err(RefusalReason::ShellWindow);
    }
    if a.style & WS_CHILD != 0 {
        return Err(RefusalReason::ChildWindow);
    }

    // tier 1b - "is this meant for the user"
    let app_window = a.ex_style & WS_EX_APPWINDOW != 0;
    if a.ex_style & WS_EX_TOOLWINDOW != 0 && !app_window {
        return Err(RefusalReason::ToolWindow);
    }
    if a.ex_style & WS_EX_NOACTIVATE != 0 && !app_window {
        return Err(RefusalReason::NoActivate);
    }
    if a.has_owner && a.style & WS_CAPTION != WS_CAPTION {
        return Err(RefusalReason::OwnedNoCaption);
    }

    // tier 2 - cross-process
    if !a.visible {
        return Err(RefusalReason::NotVisible);
    }
    if a.cloaked {
        return Err(RefusalReason::Cloaked);
    }

    // tier 3 - process. A relation, never an absolute: with UAC off it never fires,
    // and that is correct, because there is no UIPI there and the windows do move.
    if a.target_elevated && !a.self_elevated {
        return Err(RefusalReason::Elevated);
    }

    Ok(())
}

/// Placement predicate: `managed -> column | floating layer`.
///
/// `manual` is the user's override for this window, if any; it outranks every
/// automatic and lives until the window closes.
pub fn placement(a: &WindowAttrs, manual: Option<Placement>) -> Placement {
    placement_in(a, manual, false)
}

/// [`placement`] for a window the model knows to be in **application fullscreen** (it
/// covers its monitor - the model reads that off the observed frame, never off a style
/// bit). Such a window has lost its frame by definition, so the "no thick frame" tier
/// does not apply to it; every tier above it still does.
pub fn placement_in(a: &WindowAttrs, manual: Option<Placement>, fullscreen: bool) -> Placement {
    if let Some(p) = manual {
        return p;
    }
    // An owner means "companion of another window" - settings, modal, palette.
    if a.has_owner {
        return Placement::Floating;
    }
    // No thick frame covers dialogs, palettes and borderless windows in one line; an
    // application's own fullscreen is carved out by the model's reading of the frame.
    if a.style & WS_THICKFRAME == 0 && !fullscreen {
        return Placement::Floating;
    }
    // The same style tier catches "keep this above everything": the program does not
    // tile what the user asked to stay on top (issue 15). Stateless like every other
    // tier - unpin the window and the next rescan takes it into a column.
    if a.ex_style & WS_EX_TOPMOST != 0 {
        return Placement::Floating;
    }
    Placement::Column
}

/// The verdict for one window: managed here, or refused for this reason.
pub type Verdict = Result<Placement, RefusalReason>;

/// Runs both predicates in order, behind the user's own veto.
///
/// `excluded` is what the window rules said about this window, computed afresh by the
/// caller on every single observation - a predicate property is never cached, which is
/// the whole reason the kind exists: a window that goes fullscreen and loses the frame
/// that kept it tileable keeps obeying the rule. It is asked **first** because it is
/// the cheapest question here (a string compare against a file, no Win32 at all) and
/// because a person reading the refusal dump wants to see their own rule named rather
/// than whichever tier would have refused the window anyway.
pub fn verdict(a: &WindowAttrs, manual: Option<Placement>, excluded: bool) -> Verdict {
    verdict_in(a, manual, excluded, false)
}

/// [`verdict`] for a window the model knows to be in application fullscreen.
pub fn verdict_in(a: &WindowAttrs, manual: Option<Placement>, excluded: bool, fullscreen: bool) -> Verdict {
    if excluded {
        return Err(RefusalReason::ExcludedByRule);
    }
    select(a)?;
    Ok(placement_in(a, manual, fullscreen))
}

/// One recorded refusal. A refusal that leaves no trace is how a layout silently
/// breaks around a window nobody can explain.
#[derive(Clone, Debug)]
pub struct Refusal {
    pub id: WindowId,
    pub reason: RefusalReason,
    pub at_ms: u64,
    /// Whatever the shell knows about the window - hwnd, class, title, exe.
    pub identity: String,
}

/// The last N refusals, in memory, dumped to `.\data\` on demand.
#[derive(Debug)]
pub struct RefusalRing {
    cap: usize,
    items: VecDeque<Refusal>,
    /// Lifetime totals, which the ring itself cannot answer once it has wrapped.
    histogram: BTreeMap<RefusalReason, u64>,
}

impl RefusalRing {
    pub fn new(cap: usize) -> Self {
        RefusalRing {
            cap,
            items: VecDeque::new(),
            histogram: BTreeMap::new(),
        }
    }

    pub fn push(&mut self, r: Refusal) {
        *self.histogram.entry(r.reason).or_insert(0) += 1;
        if self.items.len() == self.cap {
            self.items.pop_front();
        }
        self.items.push_back(r);
    }

    pub fn iter(&self) -> impl Iterator<Item = &Refusal> {
        self.items.iter()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Lifetime count per reason, not limited by the ring's capacity.
    pub fn histogram(&self) -> &BTreeMap<RefusalReason, u64> {
        &self.histogram
    }
}

/// What changed about a window since the last time it was looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IntakeChange {
    Adopted(Placement),
    /// Still managed, but it belongs somewhere else now.
    Replaced { from: Placement, to: Placement },
    /// Was managed, stopped qualifying. It drops out of the model immediately.
    Released(RefusalReason),
    /// Refused, and refused for a different reason than last time (or for the first
    /// time). Only the *recording* is deduplicated - the predicate itself is re-run
    /// from scratch every single time.
    Refused(RefusalReason),
    /// The window is gone from the desktop.
    Vanished,
}

/// How long after a window is first seen a title rule may still decide its layer: long
/// enough for a late title (Windows Terminal renames itself a second in), too short for a
/// tab the person switches to.
pub const TITLE_GRACE_MS: u64 = 3_000;

/// Runs the predicates over observed windows and reports only what changed.
///
/// It caches no decision: `last` exists purely so the diagnostics do not repeat the
/// same 500 refusals every second. Every call re-evaluates both predicates in full.
#[derive(Debug)]
pub struct Intake {
    last: BTreeMap<WindowId, Verdict>,
    manual: BTreeMap<WindowId, Placement>,
    /// The windows whose rule hands the keyboard back to them, as of their last
    /// observation. Not a cache and not a decision: it is the newest answer and nothing
    /// else, overwritten on every event and on every rescan by [`Intake::observe`], and
    /// it lives beside `last` because the two are cleaned up by the same two doors.
    inhibit: BTreeSet<WindowId>,
    /// The windows a rule made sticky, as of their last observation - the same kind of
    /// newest answer as `inhibit`, cleaned up by the same two doors.
    sticky: BTreeSet<WindowId>,
    /// The windows a rule holds the foreground on - `hold-focus`, the same kind of newest
    /// answer as `inhibit`, cleaned up by the same two doors.
    hold: BTreeSet<WindowId>,
    /// The windows the model reads as in application fullscreen, set by the caller just
    /// before [`Intake::observe`] - the same kind of newest answer as `inhibit`, cleaned
    /// up by the same two doors.
    fullscreen: BTreeSet<WindowId>,
    /// When each window was first seen, and what title rules said about it within
    /// [`TITLE_GRACE_MS`] of that: the one remembered rule verdict, held until the window
    /// closes ([`Intake::latch`]).
    latched: BTreeMap<WindowId, (u64, Latch)>,
    pub refusals: RefusalRing,
}

impl Intake {
    pub fn new(refusal_capacity: usize) -> Self {
        Intake {
            last: BTreeMap::new(),
            manual: BTreeMap::new(),
            inhibit: BTreeSet::new(),
            sticky: BTreeSet::new(),
            hold: BTreeSet::new(),
            fullscreen: BTreeSet::new(),
            latched: BTreeMap::new(),
            refusals: RefusalRing::new(refusal_capacity),
        }
    }

    /// Does this window's rule hand it every chord the program owns? Asked about the
    /// **foreground** window and about no other, by the one caller that must know.
    pub fn inhibits_binds(&self, id: WindowId) -> bool {
        self.inhibit.contains(&id)
    }

    /// Does this window's rule keep the foreground on it? Asked about the window that
    /// held the foreground a moment ago, by the one caller that watches it move.
    pub fn holds_focus(&self, id: WindowId) -> bool {
        self.hold.contains(&id)
    }

    /// Did a rule make this window sticky?
    pub fn is_sticky(&self, id: WindowId) -> bool {
        self.sticky.contains(&id)
    }

    /// The model's reading of this window's next observation: does it cover its monitor?
    pub fn set_fullscreen(&mut self, id: WindowId, on: bool) {
        match on {
            true => self.fullscreen.insert(id),
            false => self.fullscreen.remove(&id),
        };
    }

    /// Does the model read this window as in application fullscreen right now?
    pub fn is_fullscreen(&self, id: WindowId) -> bool {
        self.fullscreen.contains(&id)
    }

    /// The user's manual strip <-> floating override. Lives until the window closes.
    pub fn set_manual(&mut self, id: WindowId, p: Option<Placement>) {
        match p {
            Some(p) => {
                self.manual.insert(id, p);
                // Every caller moves the window itself and files the change: the new verdict
                // is already the current one. Clearing it made the next observation adopt
                // the window a second time, rebuilding its record (audit F-LIFE-3).
                if let Some(Ok(_)) = self.last.get(&id) {
                    self.last.insert(id, Ok(p));
                }
            }
            None => {
                self.manual.remove(&id);
            }
        }
    }

    /// **A title rule's verdict, latched**: what title rules say about `id` within
    /// [`TITLE_GRACE_MS`] of its first sight joins what they said before, and the whole is
    /// kept until the window closes. A title matched later - a tab switched to an hour in -
    /// moves nothing, as niri's open rules do not.
    pub fn latch(&mut self, id: WindowId, titled: Latch, now_ms: u64) -> Latch {
        let (born, l) = self.latched.entry(id).or_insert((now_ms, Latch::default()));
        if now_ms.saturating_sub(*born) <= TITLE_GRACE_MS {
            l.merge(titled);
        }
        *l
    }

    /// Windows currently managed, with their placement.
    pub fn managed(&self) -> impl Iterator<Item = (WindowId, Placement)> + '_ {
        self.last
            .iter()
            .filter_map(|(id, v)| v.as_ref().ok().map(|p| (*id, *p)))
    }

    /// Re-evaluate one observed window. Returns `Some` only when the verdict differs
    /// from the previous one - the predicates themselves run in full every call.
    ///
    /// `caught` is the window rules' answer for this window, and it is a **parameter
    /// rather than state** on purpose: nothing here may cache a rule's verdict, and a
    /// rule that starts matching a window already managed must release it - or move it
    /// to the floating layer - through the same door every other change of verdict comes
    /// through.
    pub fn observe(
        &mut self,
        a: &WindowAttrs,
        now_ms: u64,
        caught: &Applied,
    ) -> Option<IntakeChange> {
        match caught.inhibit_binds {
            true => self.inhibit.insert(a.id),
            false => self.inhibit.remove(&a.id),
        };
        match caught.sticky {
            true => self.sticky.insert(a.id),
            false => self.sticky.remove(&a.id),
        };
        match caught.hold_focus {
            true => self.hold.insert(a.id),
            false => self.hold.remove(&a.id),
        };
        // **`floating` enters as an override and not as a tier**, which is the whole of
        // "the user's own gesture is not fought by the rule re-firing": the gesture is
        // already stored as `manual`, `manual` is already consulted first, and `or` is
        // therefore the entire precedence rule - gesture over rule over every automatic.
        //
        // The rule names a **layer**, not a direction, so `false` is as much an override
        // as `true` is: a window the tiers would float because it is owned or frameless
        // goes into a column when the file says so, and the tiers are not consulted at
        // all. What this cannot do is manage a window `select` refused - that verdict is
        // taken before this one, in `verdict` below.
        //
        // `sticky` asks for the layer only where `floating` said nothing: a column cannot
        // follow a viewport, so a rule that also said `floating = false` - or a person
        // who tiled the window by hand - leaves it a column and `sticky` inert.
        let layer = caught.floating.or(caught.sticky.then_some(true));
        let manual = self.manual.get(&a.id).copied().or(layer.map(|f| match f {
            true => Placement::Floating,
            false => Placement::Column,
        }));
        let now = verdict_in(a, manual, caught.exclude, self.fullscreen.contains(&a.id));
        let before = self.last.insert(a.id, now);

        if before.as_ref() == Some(&now) {
            return None;
        }

        let change = match (before, now) {
            (Some(Ok(from)), Ok(to)) => IntakeChange::Replaced { from, to },
            (_, Ok(to)) => IntakeChange::Adopted(to),
            (Some(Ok(_)), Err(reason)) => IntakeChange::Released(reason),
            (_, Err(reason)) => IntakeChange::Refused(reason),
        };

        if let Err(reason) = now {
            self.refusals.push(Refusal {
                id: a.id,
                reason,
                at_ms: now_ms,
                // Off the record itself since issue 20. The dump used to be handed an
                // empty string by the one caller that had none to give, so a refusal a
                // person went looking for named a bare handle and nothing else.
                identity: a.identity.to_string(),
            });
        }

        Some(change)
    }

    /// Drop everything not in `live` - called after each full rescan, where `live` is
    /// the `EnumWindows` result. Returns only the windows that were **managed**: a
    /// refused window leaving has nothing to leave, and `live` cannot speak for it
    /// anyway (a child window is heard about through events but is never enumerated,
    /// so reporting it as vanished would fire on every single rescan).
    pub fn retain(&mut self, live: &std::collections::HashSet<WindowId>) -> Vec<WindowId> {
        let gone: Vec<WindowId> = self
            .last
            .keys()
            .filter(|id| !live.contains(id))
            .copied()
            .collect();
        let mut lost_managed = Vec::new();
        for id in gone {
            if matches!(self.last.remove(&id), Some(Ok(_))) {
                lost_managed.push(id);
            }
            self.manual.remove(&id);
            self.inhibit.remove(&id);
            self.sticky.remove(&id);
            self.hold.remove(&id);
            self.fullscreen.remove(&id);
            self.latched.remove(&id);
        }
        lost_managed
    }

    /// Drop one window - called on `EVENT_OBJECT_DESTROY`. Reports only a window that
    /// was managed; a refused one leaves no hole behind.
    pub fn forget(&mut self, id: WindowId) -> Option<IntakeChange> {
        self.manual.remove(&id);
        self.inhibit.remove(&id);
        self.sticky.remove(&id);
        self.hold.remove(&id);
        self.fullscreen.remove(&id);
        self.latched.remove(&id);
        match self.last.remove(&id) {
            Some(Ok(_)) => Some(IntakeChange::Vanished),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> WindowAttrs {
        WindowAttrs {
            id: WindowId(1),
            readable: true,
            is_window: true,
            is_shell_window: false,
            style: WS_THICKFRAME | WS_CAPTION,
            ex_style: 0,
            has_owner: false,
            visible: true,
            cloaked: false,
            target_elevated: false,
            self_elevated: false,
            identity: Default::default(),
        }
    }

    #[test]
    fn a_plain_window_becomes_a_column() {
        let a = plain();
        assert_eq!(verdict(&a, None, false), Ok(Placement::Column));
    }

    #[test]
    fn a_rule_outranks_every_tier_and_is_never_cached() {
        let a = plain();
        assert_eq!(
            verdict(&a, None, true),
            Err(RefusalReason::ExcludedByRule),
            "the user's own veto is asked before the cost-ordered tiers"
        );
        // The same record, one observation later, with the rule no longer matching:
        // nothing here remembers the "no".
        assert_eq!(verdict(&a, None, false), Ok(Placement::Column));
    }

    #[test]
    fn tiers_refuse_on_the_first_hit_in_cost_order() {
        // A child window that is also invisible refuses as a child: tier 1a is cheaper.
        let mut a = plain();
        a.style |= WS_CHILD;
        a.visible = false;
        assert_eq!(select(&a), Err(RefusalReason::ChildWindow));

        // WS_EX_APPWINDOW rescues both tier 1b flag checks.
        let mut a = plain();
        a.ex_style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_APPWINDOW;
        assert_eq!(select(&a), Ok(()));
    }

    #[test]
    fn a_top_level_core_window_is_shell_ui() {
        // Start, Search and the taskbar's jump lists, as the log names them: topmost and
        // frameless, so without this the placement tier would float them.
        let mut a = plain();
        a.ex_style = WS_EX_TOPMOST;
        a.identity.class = Some("Windows.UI.Core.CoreWindow".into());
        assert_eq!(select(&a), Err(RefusalReason::ShellWindow));
    }

    #[test]
    fn elevation_is_a_relation_not_an_absolute() {
        let mut a = plain();
        a.target_elevated = true;
        a.self_elevated = true;
        assert_eq!(select(&a), Ok(())); // UAC off: everything is elevated, nothing refuses
        a.self_elevated = false;
        assert_eq!(select(&a), Err(RefusalReason::Elevated));
    }

    #[test]
    fn no_thick_frame_floats_and_the_user_can_override_it_back() {
        let mut a = plain();
        a.style = WS_CAPTION;
        assert_eq!(placement(&a, None), Placement::Floating);
        assert_eq!(placement(&a, Some(Placement::Column)), Placement::Column);
    }

    #[test]
    fn a_tiling_rule_moves_the_layer_and_never_resurrects_a_refusal() {
        // `select` runs before `placement`, so the one thing a rule may not do is left
        // untouched by the one it now may: `floating = false` is a say about the layer of
        // a window reality already allows, never about whether it is managed at all.
        let mut intake = Intake::new(8);
        let tiled = Applied {
            floating: Some(false),
            ..Applied::default()
        };

        let mut dialog = plain();
        dialog.has_owner = true;
        dialog.style = WS_CAPTION;
        assert_eq!(
            intake.observe(&dialog, 0, &Applied::default()),
            Some(IntakeChange::Adopted(Placement::Floating))
        );
        assert_eq!(
            intake.observe(&dialog, 1, &tiled),
            Some(IntakeChange::Replaced {
                from: Placement::Floating,
                to: Placement::Column
            })
        );

        let mut child = plain();
        child.id = WindowId(2);
        child.style |= WS_CHILD;
        assert_eq!(
            intake.observe(&child, 2, &tiled),
            Some(IntakeChange::Refused(RefusalReason::ChildWindow))
        );
    }

    #[test]
    fn a_refused_window_is_re_evaluated_and_can_be_adopted_later() {
        let mut intake = Intake::new(8);
        let mut splash = plain();
        splash.style = WS_CAPTION; // no thick frame yet, but still selected
        splash.visible = false;

        assert_eq!(
            intake.observe(&splash, 0, &Applied::default()),
            Some(IntakeChange::Refused(RefusalReason::NotVisible))
        );
        // Same verdict twice: recorded once, but still re-evaluated.
        assert_eq!(intake.observe(&splash, 1, &Applied::default()), None);

        splash.visible = true;
        splash.style = WS_CAPTION | WS_THICKFRAME;
        assert_eq!(
            intake.observe(&splash, 2, &Applied::default()),
            Some(IntakeChange::Adopted(Placement::Column))
        );

        // And it drops straight back out when it stops qualifying.
        splash.cloaked = true;
        assert_eq!(
            intake.observe(&splash, 3, &Applied::default()),
            Some(IntakeChange::Released(RefusalReason::Cloaked))
        );
        assert_eq!(intake.refusals.len(), 2);
    }

    #[test]
    fn only_a_managed_window_can_vanish() {
        use std::collections::HashSet;
        let mut intake = Intake::new(8);

        let managed = plain();
        let mut refused = plain();
        refused.id = WindowId(2);
        refused.style |= WS_CHILD; // a child: heard through events, never enumerated
        intake.observe(&managed, 0, &Applied::default());
        intake.observe(&refused, 0, &Applied::default());

        // Neither is in the EnumWindows result. Only the managed one is a loss.
        assert_eq!(intake.retain(&HashSet::new()), vec![managed.id]);
        // And the child is gone from the bookkeeping too, so it cannot report twice.
        assert_eq!(intake.retain(&HashSet::new()), Vec::<WindowId>::new());

        assert_eq!(intake.forget(refused.id), None);
    }

    #[test]
    fn the_ring_wraps_but_the_histogram_does_not() {
        let mut ring = RefusalRing::new(2);
        for i in 0..5u64 {
            ring.push(Refusal {
                id: WindowId(i),
                reason: RefusalReason::Cloaked,
                at_ms: i,
                identity: String::new(),
            });
        }
        assert_eq!(ring.len(), 2);
        assert_eq!(ring.histogram()[&RefusalReason::Cloaked], 5);
    }
}

/// How long after the person's own switch - Alt+Tab, the Win key, a click outside the
/// held window, one of NiriWin's chords - a foreground change still counts as theirs.
/// Windows activates on the key's or the button's release and the switcher takes the
/// foreground on its own, so the window is a beat, not an instant.
///
/// ponytail: one fixed grace. A background program that raises itself inside that beat
/// after a real switch gets through; tie the switch to its target if that ever shows up.
pub const HOLD_GRACE_MS: u64 = 1000;

/// **`hold-focus`'s one verdict**: the foreground just moved off a window a rule holds -
/// is it handed straight back?
///
/// * `standing` - the held window still exists, is visible and is not minimized. A window
///   that closed, hid or was minimized is holding nothing.
/// * `same_program` - the new foreground belongs to the held window's own process: a
///   game's launcher or settings window is still the game.
/// * `since_switch_ms` - how long ago the person last asked for a switch; `None` when
///   they never have.
pub fn takes_focus_back(standing: bool, same_program: bool, since_switch_ms: Option<u64>) -> bool {
    standing && !same_program && since_switch_ms.map_or(true, |ms| ms > HOLD_GRACE_MS)
}
