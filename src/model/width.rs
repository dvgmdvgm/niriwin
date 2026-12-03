//! Column width: presets, the cycle, the ladder, and assigned versus actual.
//!
//! Settled by issue `17-window-refusing-column-width.md`.
//!
//! Two numbers, and they are never confused:
//!
//! - **assigned** - what the model asked for. Its sole author, and the number the
//!   user's gestures move. It is asked for again on *every* placement and never
//!   replaced by the observed one, which is why a window whose floor drops is
//!   discovered for free.
//! - **actual** - the widest its windows landed at. This is *the* width of the
//!   column for every purpose downstream: neighbour positions, parking, edge rules,
//!   curtain stand-ins.

/// The preset cycle: fractions of the viewport's **work area**, never of the monitor
/// (the curtain is raised over the work area too, or the taskbar blinks on every
/// scroll - issue 15).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WidthPreset {
    OneThird,
    Half,
    TwoThirds,
    Full,
}

/// **The default cycle, in order** - and only the default: config orders and subsets
/// these four rungs, and [`crate::model::config::Config::width_cycle`] is what the model
/// actually walks. Wrapping happens off the last rung only.
///
/// The four **steps** are not configurable, and that is a decision rather than an
/// omission: an arbitrary fraction in the cycle would drag a name for itself into the
/// persistent file's vocabulary, which spells widths as words. What a user can say is
/// which rungs the cycle has and in which order - **with full width always last**, or
/// the full-width verb would have nothing to address.
pub const CYCLE: [WidthPreset; 4] = [
    WidthPreset::OneThird,
    WidthPreset::Half,
    WidthPreset::TwoThirds,
    WidthPreset::Full,
];

impl WidthPreset {
    pub fn fraction(self) -> f64 {
        match self {
            WidthPreset::OneThird => 1.0 / 3.0,
            WidthPreset::Half => 1.0 / 2.0,
            WidthPreset::TwoThirds => 2.0 / 3.0,
            WidthPreset::Full => 1.0,
        }
    }

    /// The width formula, **gap share included from day one**.
    ///
    /// `n` columns of fraction `1/n` tile the work area edge to edge at any gap:
    /// `n * (f * (W + g) - g) + (n - 1) * g == W`. At `g == 0` - v0's gap - it
    /// collapses to `f * W`, so introducing a nonzero gap later does not redefine
    /// what "one third" means (issue 17).
    pub fn width(self, work_area_w: f64, gap: f64) -> f64 {
        self.fraction() * (work_area_w + gap) - gap
    }

    /// Next rung of `cycle`, wrapping off the top.
    ///
    /// A preset **config subset away** is not on the cycle at all, and stepping from it
    /// is the ladder rather than the cycle: the nearest rung strictly wider, wrapping to
    /// the first when there is none. That is the same answer a custom width already
    /// gets, so a column that was 1/2 when the user removed 1/2 behaves like a column
    /// that is merely an odd number of pixels wide.
    pub fn wider(self, cycle: &[WidthPreset]) -> WidthPreset {
        self.step(cycle, true)
    }

    /// Previous rung, wrapping off the bottom.
    pub fn narrower(self, cycle: &[WidthPreset]) -> WidthPreset {
        self.step(cycle, false)
    }

    fn step(self, cycle: &[WidthPreset], up: bool) -> WidthPreset {
        // Full width is always the last rung, so the cycle is never empty.
        let last = cycle.last().copied().unwrap_or(WidthPreset::Full);
        match cycle.iter().position(|p| *p == self) {
            Some(i) if up => cycle[(i + 1) % cycle.len()],
            Some(i) => cycle[(i + cycle.len() - 1) % cycle.len()],
            None if up => nearest(cycle, self.fraction(), true).unwrap_or(cycle[0]),
            None => nearest(cycle, self.fraction(), false).unwrap_or(last),
        }
    }
}

/// The rung of `cycle` nearest `f` on the given side, strictly. By fraction rather than
/// by position: the ladder is a ladder whatever order the cycle was written in.
fn nearest(cycle: &[WidthPreset], f: f64, up: bool) -> Option<WidthPreset> {
    cycle
        .iter()
        .copied()
        .filter(|p| if up { p.fraction() > f } else { p.fraction() < f })
        .min_by(|a, b| {
            let (a, b) = ((a.fraction() - f).abs(), (b.fraction() - f).abs());
            a.total_cmp(&b)
        })
}

/// What a column stores: a preset (a fraction) or a custom number of logical pixels.
///
/// Storing only the number is wrong: a workspace migrates between monitors, and a
/// "third" that left a 4K monitor would arrive on 1080p as an arbitrary fraction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AssignedWidth {
    Preset(WidthPreset),
    /// Device pixels, straight from the mouse gesture - the pointer's own units,
    /// which are the monitor's. Continuous.
    Custom(f64),
}

impl AssignedWidth {
    pub fn resolve(self, work_area_w: f64, gap: f64) -> f64 {
        match self {
            AssignedWidth::Preset(p) => p.width(work_area_w, gap),
            AssignedWidth::Custom(px) => px,
        }
    }
}

/// A new column's default. Window rules will override it later through the reserved
/// default-width hook, which speaks this same vocabulary.
pub const DEFAULT_WIDTH: AssignedWidth = AssignedWidth::Preset(WidthPreset::OneThird);

/// The cycle's preset **strictly wider** than `width` and nearest to it. `None` on the
/// top rung.
pub fn ladder_up(
    cycle: &[WidthPreset],
    width: f64,
    work_area_w: f64,
    gap: f64,
) -> Option<WidthPreset> {
    rung(cycle, width, work_area_w, gap, true)
}

/// The same ladder, walked the other way. `None` on the bottom rung.
pub fn ladder_down(
    cycle: &[WidthPreset],
    width: f64,
    work_area_w: f64,
    gap: f64,
) -> Option<WidthPreset> {
    rung(cycle, width, work_area_w, gap, false)
}

fn rung(
    cycle: &[WidthPreset],
    width: f64,
    work_area_w: f64,
    gap: f64,
    up: bool,
) -> Option<WidthPreset> {
    cycle
        .iter()
        .copied()
        .filter(|p| {
            let w = p.width(work_area_w, gap);
            if up { w > width } else { w < width }
        })
        .min_by(|a, b| {
            let d = |p: &WidthPreset| (p.width(work_area_w, gap) - width).abs();
            d(a).total_cmp(&d(b))
        })
}

/// Where the **lone-column rule** stands on one column - config's
/// `full-width-when-alone`, applied by [`crate::model::layout`] on every relayout.
///
/// Three states rather than a remembered width and a flag: the rule has to be safe to
/// re-run on every relayout, and it must not take back a width the user named while
/// looking at a column that happens to be the only one on its workspace.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Alone {
    /// The rule has not taken this column, and may.
    Free,
    /// The rule is holding it at full width. This is the width it took.
    Held(AssignedWidth),
    /// The user named a width while the column was alone. Hands off until a neighbour
    /// appears - which ends the hold anyway.
    Loose,
}

/// The column's width state: the assigned width plus the one thing the full-width
/// toggle needs to be a toggle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnWidth {
    pub assigned: AssignedWidth,
    /// What the maximize button will put back. Not persisted across a restart, and
    /// dropped the moment a cycle step moves the width by other means.
    before_full: Option<AssignedWidth>,
    /// The lone-column rule's hold on this column. Not persisted either: it is a fact
    /// about the strip as it stands, and the next relayout re-derives it.
    alone: Alone,
}

impl Default for ColumnWidth {
    fn default() -> Self {
        ColumnWidth {
            assigned: DEFAULT_WIDTH,
            before_full: None,
            alone: Alone::Free,
        }
    }
}

impl ColumnWidth {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn preset(p: WidthPreset) -> Self {
        ColumnWidth {
            assigned: AssignedWidth::Preset(p),
            ..Self::default()
        }
    }

    /// The mouse gesture's continuous width, at a column's **birth**. An edit of a
    /// column already standing is [`ColumnWidth::set_custom`] - only an edit ends the
    /// lone-column rule's hold, and a birth has none to end.
    pub fn custom(px: f64) -> Self {
        ColumnWidth {
            assigned: AssignedWidth::Custom(px),
            ..Self::default()
        }
    }

    /// The same width, set on a column already standing: the mouse gesture, the
    /// experimental frame resize, and the expand verb. The user named it, so the
    /// lone-column rule lets go.
    pub fn set_custom(&mut self, px: f64) {
        self.assigned = AssignedWidth::Custom(px);
        self.before_full = None;
        self.chosen();
    }

    /// **The lone-column rule takes the column**: full width, remembering what it took
    /// for the neighbour that ends the hold. Idempotent - the rule runs on every
    /// relayout rather than on a transition somebody has to detect.
    pub fn fill_alone(&mut self) {
        if self.alone == Alone::Free {
            self.alone = Alone::Held(self.assigned);
            self.assigned = AssignedWidth::Preset(WidthPreset::Full);
        }
    }

    /// A neighbour appeared, or the rule was switched off: give back exactly what was
    /// taken, and be free to take again next time this column is alone. A column the
    /// rule never held keeps its width - this is not a reset.
    pub fn release_alone(&mut self) {
        if let Alone::Held(w) = self.alone {
            self.assigned = w;
        }
        self.alone = Alone::Free;
    }

    /// The user named a width. Ends the rule's hold: without this, every width verb on
    /// a lone column would be undone by the next relayout.
    fn chosen(&mut self) {
        if self.alone != Alone::Free {
            self.alone = Alone::Loose;
        }
    }

    pub fn resolve(&self, work_area_w: f64, gap: f64) -> f64 {
        self.assigned.resolve(work_area_w, gap)
    }

    /// One step wider. From a preset this is the cycle; from a custom width it is the
    /// **ladder** - the nearest preset strictly wider than the column's *actual*
    /// width, never a remembered index. From 47 % "wider" gives 1/2.
    pub fn wider(&mut self, cycle: &[WidthPreset], actual: f64, work_area_w: f64, gap: f64) {
        // A cycle with no rungs has no step to take. Config cannot produce one - full
        // width is appended to every cycle - and this is the guard rather than a panic.
        if cycle.is_empty() {
            return;
        }
        self.assigned = AssignedWidth::Preset(match self.assigned {
            AssignedWidth::Preset(p) => p.wider(cycle),
            // Wrapping happens off the top rung only, so a custom width above full
            // width is the one custom case that wraps.
            AssignedWidth::Custom(_) => {
                ladder_up(cycle, actual, work_area_w, gap).unwrap_or(cycle[0])
            }
        });
        self.before_full = None;
        self.chosen();
    }

    /// One step narrower - the same ladder, walked the other way.
    pub fn narrower(&mut self, cycle: &[WidthPreset], actual: f64, work_area_w: f64, gap: f64) {
        if cycle.is_empty() {
            return;
        }
        self.assigned = AssignedWidth::Preset(match self.assigned {
            AssignedWidth::Preset(p) => p.narrower(cycle),
            AssignedWidth::Custom(_) => ladder_down(cycle, actual, work_area_w, gap)
                .unwrap_or(cycle[cycle.len() - 1]),
        });
        self.before_full = None;
        self.chosen();
    }

    /// The native maximize button: full width <-> previous width. A toggle, not a
    /// step of the cycle - the button already means "maximize / restore" to the user
    /// and there is nothing to re-teach here.
    pub fn toggle_full(&mut self) {
        if self.assigned == AssignedWidth::Preset(WidthPreset::Full) {
            // The lone-column rule's remembered width answers "restore" when the rule
            // is what made the column full: the button means the width it had before
            // anything made it full, and the shipped default is not that.
            let held = match self.alone {
                Alone::Held(w) => Some(w),
                _ => None,
            };
            self.assigned = self.before_full.take().or(held).unwrap_or(DEFAULT_WIDTH);
        } else {
            self.before_full = Some(self.assigned);
            self.assigned = AssignedWidth::Preset(WidthPreset::Full);
        }
        self.chosen();
    }
}

/// What one placement episode does about the widths of one column's windows.
#[derive(Clone, Debug, PartialEq)]
pub struct WidthPlan {
    /// What every window is asked for first. Always the assigned width - the
    /// observed one never enters a request.
    pub request: f64,
    /// The widest its windows landed at. The column's width for everything
    /// downstream.
    pub actual: f64,
    /// The **single** equalizing pass: the windows re-asked at `actual`, by index.
    /// Empty when the widest landed at the assigned width and there is nothing to
    /// equalize.
    pub equalize: Vec<usize>,
    /// Where each window ends up, position-matched with the input.
    pub landed: Vec<f64>,
}

/// The width arithmetic of one column, in one pass.
///
/// `floors` is what reality reported: the width each window last landed at when
/// asked for less. A window that will not go narrower is a *fact* of the window,
/// like its title - never resistance, never a strike, never a reason to float it.
///
/// **Exactly one equalizing pass, never iterated.** The windows that took the
/// assigned width are re-asked at the column's actual width, so a column is not left
/// with windows of different widths - the definition of a column would stop being
/// true. A second pass could only chase a window that already refused, and would
/// loop on a live foreign window.
///
/// `ponytail:` one pass; the ragged remainder when a floor sits strictly between the
/// assigned and the actual width is cosmetic. A second pass goes in only if such
/// windows are ever actually met.
pub fn plan_column_widths(assigned: f64, floors: &[f64]) -> WidthPlan {
    let landed_first: Vec<f64> = floors.iter().map(|f| assigned.max(*f)).collect();
    let actual = landed_first.iter().copied().fold(assigned, f64::max);

    let equalize: Vec<usize> = if actual > assigned {
        (0..floors.len()).filter(|i| floors[*i] <= assigned).collect()
    } else {
        Vec::new()
    };

    let landed = floors
        .iter()
        .enumerate()
        .map(|(i, f)| {
            if equalize.contains(&i) {
                actual.max(*f)
            } else {
                landed_first[i]
            }
        })
        .collect();

    WidthPlan {
        request: assigned,
        actual,
        equalize,
        landed,
    }
}
