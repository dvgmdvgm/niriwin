//! Logical-pixel geometry. Device pixels do not exist above the Win32 boundary.
//!
//! Everything here is `f64` on purpose: the strip is a **continuous** axis, so a
//! fractional scroll offset is a real position and not an error state (issue 07).
//! Rounding happens exactly once, in [`Rect::clip`], at the moment the numbers stop
//! being the model's and become the shell's.

/// The hard OS coordinate clip. Exceeding it does not fail loudly - it kills the
/// whole `DeferWindowPos` batch silently (measured), which is why every coordinate
/// passes through [`clip_coord`] before any call.
pub const COORD_MIN: i32 = -32768;
pub const COORD_MAX: i32 = 32767;

/// An axis-aligned rectangle in the **device pixels** of the monitor it is on - the
/// units Win32 hands rectangles over in, and the units the layout works in. What the
/// config file spells is logical and is converted on the way in, by `Layout::device`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Rect { x, y, w, h }
    }

    /// From edges, the way Win32 hands rectangles over.
    pub fn from_edges(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        Rect {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    /// A rectangle with no area shows nothing, so it intersects nothing.
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }

    /// Touching edges do not intersect: a window whose left edge sits exactly on the
    /// viewport's right edge shows not one pixel.
    pub fn intersects(&self, other: &Rect) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// A rectangle of `size` held by `grip` (fractions of it) at the point `at`, on whole pixels.
    pub fn held_at(at: (f64, f64), grip: (f64, f64), (w, h): (f64, f64)) -> Rect {
        Rect::new((at.0 - grip.0 * w).round(), (at.1 - grip.1 * h).round(), w, h)
    }

    /// What both cover; `None` when it has no area.
    pub fn intersection(&self, other: &Rect) -> Option<Rect> {
        let r = Rect::from_edges(self.x.max(other.x), self.y.max(other.y), self.right().min(other.right()), self.bottom().min(other.bottom()));
        (!r.is_empty()).then_some(r)
    }

    /// Moved the least it takes to sit inside `work`; wider or taller than it, left at its top-left
    /// corner rather than resized.
    pub fn nudged_into(self, work: Rect) -> Rect {
        Rect::new(
            self.x.clamp(work.x, (work.right() - self.w).max(work.x)),
            self.y.clamp(work.y, (work.bottom() - self.h).max(work.y)),
            self.w,
            self.h,
        )
    }

    /// The smallest rectangle covering both. Empty rectangles are not special-cased:
    /// every caller unions rectangles that are already real.
    pub fn union(self, other: Rect) -> Rect {
        Rect::from_edges(
            self.x.min(other.x),
            self.y.min(other.y),
            self.right().max(other.right()),
            self.bottom().max(other.bottom()),
        )
    }

    pub fn contains(&self, other: &Rect) -> bool {
        self.x <= other.x
            && self.y <= other.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }

    /// Whether a point falls inside, **half-open**: the left and top edges belong to
    /// this rectangle and the right and bottom ones to whatever is next to it. Every
    /// hit test above the shell asks it this way, so a point on a seam can never be
    /// claimed by two neighbours at once.
    pub fn holds(&self, p: (f64, f64)) -> bool {
        p.0 >= self.x && p.0 < self.right() && p.1 >= self.y && p.1 < self.bottom()
    }

    /// The same rectangle shrunk by `d` on all four sides. **The one place a margin
    /// enters the arithmetic** (issue 16): the layout area is the work area, inset
    /// once, and no formula downstream grows a margin term of its own.
    ///
    /// `d` is ceilinged at a quarter of each dimension *separately*, so the ceiling
    /// falls out of the arithmetic rather than being chosen: two opposite edges can
    /// never eat more than half the rectangle, and an inset that would turn one
    /// inside out is not spellable. A negative `d` insets by nothing - a margin makes
    /// a rectangle smaller or leaves it alone, it never grows one.
    pub fn inset(&self, d: f64) -> Rect {
        self.inset_sides(d, d, d, d)
    }

    /// [`Rect::inset`] with a distance per side; each is ceilinged at a quarter of the
    /// extent it eats into, so opposite sides together never take more than half.
    pub fn inset_sides(&self, left: f64, right: f64, top: f64, bottom: f64) -> Rect {
        let ceiling = |d: f64, extent: f64| d.min(extent / 4.0).max(0.0);
        let (l, r) = (ceiling(left, self.w), ceiling(right, self.w));
        let (t, b) = (ceiling(top, self.h), ceiling(bottom, self.h));
        Rect::new(self.x + l, self.y + t, self.w - l - r, self.h - t - b)
    }

    /// Where the point `p` is in this rectangle, as fractions of its width and height (clamped to 0..=1):
    /// what a thumbnail is held by.
    pub fn grip_of(&self, p: (f64, f64)) -> (f64, f64) {
        let (x, y) = self.fractions_of(p);
        (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
    }

    /// [`Rect::grip_of`] unclamped: a point outside the rectangle is a fraction below 0 or above 1.
    pub fn fractions_of(&self, p: (f64, f64)) -> (f64, f64) {
        ((p.0 - self.x) / self.w.max(1.0), (p.1 - self.y) / self.h.max(1.0))
    }

    pub fn translate(&self, dx: f64, dy: f64) -> Rect {
        Rect {
            x: self.x + dx,
            y: self.y + dy,
            ..*self
        }
    }

    /// The same centre, both sides scaled by `k`.
    pub fn scaled_about_centre(&self, k: f64) -> Rect {
        let (w, h) = (self.w * k, self.h * k);
        Rect::new(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h)
    }

    /// Device-space edges, every one inside the OS clip.
    /// The size is rounded on its own rather than as the difference of two rounded edges,
    /// so a window keeps its pixel size wherever it lies and a move never resizes it.
    pub fn clip(&self) -> ClipRect {
        let far = |near: f64, extent: f64| clip_coord(near.round() + extent.round());
        ClipRect {
            left: clip_coord(self.x),
            top: clip_coord(self.y),
            right: far(self.x, self.w),
            bottom: far(self.y, self.h),
        }
    }

    /// Test helper for the rounding-tolerant comparisons the arithmetic produces.
    pub fn approx_eq(&self, other: &Rect, eps: f64) -> bool {
        (self.x - other.x).abs() <= eps
            && (self.y - other.y).abs() <= eps
            && (self.w - other.w).abs() <= eps
            && (self.h - other.h).abs() <= eps
    }
}

/// A rectangle as the shell will hand it to Win32: whole numbers, inside the clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl ClipRect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// One logical coordinate, rounded and clipped to the OS range.
pub fn clip_coord(v: f64) -> i32 {
    if v.is_nan() {
        return 0;
    }
    let r = v.round();
    if r <= COORD_MIN as f64 {
        COORD_MIN
    } else if r >= COORD_MAX as f64 {
        COORD_MAX
    } else {
        r as i32
    }
}

/// The monitor half of a viewport: what a monitor lends the workspace looking at it.
///
/// The workspace half - the scroll offset and the focused column - belongs to the
/// workspace and is not here (CONTEXT.md: the viewport is a pairing of two owners,
/// not a third entity).
///
/// `work_area` is the rectangle every fraction is taken of; `monitor` is the
/// monitor's full bounds, needed to tell the taskbar strip (a peeking edge) from a
/// real seam with the next monitor.
///
/// **What the layout puts in `work_area` is the layout area** - the OS's work area
/// already inset by the margin ([`Rect::inset`], issue 16). The name is kept because
/// nothing here changes: a fraction is still taken of it, and an edge is still an
/// edge. Two consequences fall out of that and are the whole of "a margin is not a
/// wall": a column bleeding into the margin band overhangs this rectangle while
/// staying inside `monitor`, so [`crate::model::presence::edge_verdict`] calls it
/// peeking and it is shown, not parked; and a column that has slid *wholly* into the
/// band no longer intersects this rectangle, so it parks without a sliver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub monitor: Rect,
    pub work_area: Rect,
}

impl Viewport {
    pub fn new(monitor: Rect, work_area: Rect) -> Self {
        Viewport { monitor, work_area }
    }

    /// No taskbar, no reserved bars: the whole monitor is usable.
    pub fn whole(monitor: Rect) -> Self {
        Viewport {
            monitor,
            work_area: monitor,
        }
    }
}

/// The minimal shift of a scroll offset that brings `[start, start + len]` fully
/// into a window of `span`, starting from `from`.
///
/// One function for both axes: horizontally the strip scrolls from its current
/// offset, vertically the column scrolls from zero. Longer than the span - align to
/// the near edge, which is the only thing "fully in" can mean then.
pub fn minimal_shift(from: f64, start: f64, len: f64, span: f64) -> f64 {
    let hi = start;
    let lo = start + len - span;
    if lo >= hi {
        hi
    } else {
        from.clamp(lo, hi)
    }
}
