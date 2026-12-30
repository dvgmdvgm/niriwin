//! **Timed animation on Material 3 Expressive curves** (the frame shell,
//! `.scratch/caelestia-shell/spec.md`). The rest of the program moves on springs
//! ([`crate::model::spring`]); caelestia moves on cubic-bezier curves with fixed durations,
//! and its look - the slight overshoot of a drawer sliding out of the border - is those
//! curves. So the frame shell keeps them exactly: a [`Curve`] is caelestia's list of
//! bezier segments, an [`Anim`] is QML's `Behavior { Anim {} }` - retargeting starts a
//! new run from wherever the value is now, for the full duration.
//!
//! Pure: time is a number of milliseconds the caller supplies.

/// One cubic-bezier segment from the previous segment's end to `end`, control points
/// `c1` and `c2` (absolute, in the 0..1 square of the whole curve).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub c1: (f64, f64),
    pub c2: (f64, f64),
    pub end: (f64, f64),
}

/// An easing curve: one or more bezier segments from (0, 0) to (1, 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    segs: [Segment; 2],
    n: usize,
    /// A spring's damping ratio instead of the segments, when it is not 0.
    damping: f64,
}

/// One cubic bezier from (0, 0) to (1, 1).
pub const fn one(c1x: f64, c1y: f64, c2x: f64, c2y: f64) -> Curve {
    let s = Segment { c1: (c1x, c1y), c2: (c2x, c2y), end: (1.0, 1.0) };
    Curve { segs: [s, s], n: 1, damping: 0.0 }
}

/// **A spring let go at 0**, at rest on 1 when the time is up: `damping` below 1 passes the mark and
/// comes back, 1 does not pass it.
pub const fn spring(damping: f64) -> Curve {
    Curve { damping, ..one(0.0, 0.0, 1.0, 1.0) }
}

/// Material 3 standard.
pub const STANDARD: Curve = one(0.2, 0.0, 0.0, 1.0);
pub const STANDARD_ACCEL: Curve = one(0.3, 0.0, 1.0, 1.0);
pub const STANDARD_DECEL: Curve = one(0.0, 0.0, 0.0, 1.0);
/// Material 3 emphasized: two segments.
pub const EMPHASIZED: Curve = Curve {
    segs: [
        Segment { c1: (0.05, 0.0), c2: (0.133333, 0.06), end: (0.166666, 0.4) },
        Segment { c1: (0.208333, 0.82), c2: (0.25, 1.0), end: (1.0, 1.0) },
    ],
    n: 2,
    damping: 0.0,
};
pub const EMPHASIZED_ACCEL: Curve = one(0.3, 0.0, 0.8, 0.15);
pub const EMPHASIZED_DECEL: Curve = one(0.05, 0.7, 0.1, 1.0);
/// Expressive spatial curves overshoot: position and size.
pub const FAST_SPATIAL: Curve = one(0.42, 1.67, 0.21, 0.9);
pub const DEFAULT_SPATIAL: Curve = one(0.38, 1.21, 0.22, 1.0);
pub const SLOW_SPATIAL: Curve = one(0.39, 1.29, 0.35, 0.98);
/// Expressive effects curves do not: opacity and colour.
pub const FAST_EFFECTS: Curve = one(0.31, 0.94, 0.34, 1.0);
pub const DEFAULT_EFFECTS: Curve = one(0.34, 0.8, 0.34, 1.0);
pub const SLOW_EFFECTS: Curve = one(0.34, 0.88, 0.34, 1.0);

fn bez(p0: f64, p1: f64, p2: f64, p3: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    u * u * u * p0 + 3.0 * u * u * t * p1 + 3.0 * u * t * t * p2 + t * t * t * p3
}

fn bez_d(p0: f64, p1: f64, p2: f64, p3: f64, t: f64) -> f64 {
    let u = 1.0 - t;
    3.0 * u * u * (p1 - p0) + 6.0 * u * t * (p2 - p1) + 3.0 * t * t * (p3 - p2)
}

impl Curve {
    /// The eased progress at `x` (0..1 of the duration). Spatial curves leave 0..1 on the
    /// way - that is the overshoot.
    pub fn at(&self, x: f64) -> f64 {
        if x <= 0.0 {
            return 0.0;
        }
        if x >= 1.0 {
            return 1.0;
        }
        if self.damping > 0.0 {
            // Stiff enough that what is left at the end is under a thousandth.
            let (z, w) = (self.damping, 7.5 / self.damping);
            let gone = if z < 1.0 {
                let wd = w * (1.0 - z * z).sqrt();
                (-z * w * x).exp() * ((wd * x).cos() + z * w / wd * (wd * x).sin())
            } else {
                (-w * x).exp() * (1.0 + w * x)
            };
            return 1.0 - gone * (1.0 - x.powi(6));
        }
        let mut start = (0.0, 0.0);
        for seg in &self.segs[..self.n] {
            if x <= seg.end.0 || std::ptr::eq(seg, &self.segs[self.n - 1]) {
                let (x0, x1, x2, x3) = (start.0, seg.c1.0, seg.c2.0, seg.end.0);
                let (y0, y1, y2, y3) = (start.1, seg.c1.1, seg.c2.1, seg.end.1);
                // Newton on x(t) = x, then bisection if it wanders.
                let mut t = ((x - x0) / (x3 - x0)).clamp(0.0, 1.0);
                for _ in 0..8 {
                    let err = bez(x0, x1, x2, x3, t) - x;
                    if err.abs() < 1e-7 {
                        return bez(y0, y1, y2, y3, t);
                    }
                    let d = bez_d(x0, x1, x2, x3, t);
                    if d.abs() < 1e-6 {
                        break;
                    }
                    t = (t - err / d).clamp(0.0, 1.0);
                }
                let (mut lo, mut hi) = (0.0, 1.0);
                t = 0.5;
                for _ in 0..40 {
                    let v = bez(x0, x1, x2, x3, t);
                    if (v - x).abs() < 1e-7 {
                        break;
                    }
                    if v < x {
                        lo = t;
                    } else {
                        hi = t;
                    }
                    t = (lo + hi) / 2.0;
                }
                return bez(y0, y1, y2, y3, t);
            }
            start = seg.end;
        }
        1.0
    }
}

/// caelestia's named animation types: a duration and a curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub ms: f64,
    pub curve: Curve,
}

pub const M_STANDARD_SMALL: Motion = Motion { ms: 200.0, curve: STANDARD };
pub const M_STANDARD: Motion = Motion { ms: 400.0, curve: STANDARD };
pub const M_STANDARD_LARGE: Motion = Motion { ms: 600.0, curve: STANDARD };
pub const M_EMPHASIZED_SMALL: Motion = Motion { ms: 200.0, curve: EMPHASIZED };
pub const M_EMPHASIZED: Motion = Motion { ms: 400.0, curve: EMPHASIZED };
pub const M_FAST_SPATIAL: Motion = Motion { ms: 350.0, curve: FAST_SPATIAL };
/// The default of every `Anim {}`: drawer reveals, tab slides, the workspace pill.
pub const M_DEFAULT_SPATIAL: Motion = Motion { ms: 500.0, curve: DEFAULT_SPATIAL };
pub const M_SLOW_SPATIAL: Motion = Motion { ms: 650.0, curve: SLOW_SPATIAL };
pub const M_FAST_EFFECTS: Motion = Motion { ms: 150.0, curve: FAST_EFFECTS };
pub const M_DEFAULT_EFFECTS: Motion = Motion { ms: 200.0, curve: DEFAULT_EFFECTS };
pub const M_SLOW_EFFECTS: Motion = Motion { ms: 300.0, curve: SLOW_EFFECTS };
/// Notification enter / dismiss.
pub const M_ENTER: Motion = Motion { ms: 500.0, curve: EMPHASIZED_DECEL };

/// A value that moves to its target along a [`Motion`]. Retargeting mid-run starts a new
/// run from the current value, as QML's `Behavior` does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anim {
    from: f64,
    to: f64,
    start_ms: f64,
    motion: Motion,
    /// The duration scale (`appearance.anim.durations.scale`); 0 snaps.
    scale: f64,
}

impl Anim {
    pub fn new(value: f64, motion: Motion) -> Anim {
        Anim { from: value, to: value, start_ms: f64::NEG_INFINITY, motion, scale: 1.0 }
    }

    pub fn with_scale(mut self, scale: f64) -> Anim {
        self.scale = scale.max(0.0);
        self
    }

    pub fn set_scale(&mut self, scale: f64) {
        self.scale = scale.max(0.0);
    }

    pub fn target(&self) -> f64 {
        self.to
    }

    fn duration(&self) -> f64 {
        self.motion.ms * self.scale
    }

    /// The value at `now_ms`.
    pub fn at(&self, now_ms: f64) -> f64 {
        let d = self.duration();
        if d <= 0.0 || now_ms - self.start_ms >= d {
            return self.to;
        }
        let x = ((now_ms - self.start_ms) / d).max(0.0);
        self.from + (self.to - self.from) * self.motion.curve.at(x)
    }

    /// Head for `to` from wherever the value is at `now_ms`. Heading for the target it
    /// already has changes nothing.
    pub fn go(&mut self, to: f64, now_ms: f64) {
        if to == self.to {
            return;
        }
        self.from = self.at(now_ms);
        self.to = to;
        self.start_ms = now_ms;
    }

    /// Head for `to` along another motion (a hide that is not the show's reverse).
    pub fn go_with(&mut self, to: f64, motion: Motion, now_ms: f64) {
        if to == self.to {
            return;
        }
        self.from = self.at(now_ms);
        self.to = to;
        self.start_ms = now_ms;
        self.motion = motion;
    }

    /// Jump: no run.
    pub fn snap(&mut self, to: f64) {
        self.from = to;
        self.to = to;
        self.start_ms = f64::NEG_INFINITY;
    }

    /// Whether the value still moves at `now_ms`.
    pub fn running(&self, now_ms: f64) -> bool {
        now_ms - self.start_ms < self.duration()
    }
}

impl Motion {
    /// The same motion stretched by the duration scale; 0 makes it instant.
    pub fn scaled(self, scale: f64) -> Motion {
        Motion { ms: self.ms * scale.max(0.0), ..self }
    }
}

/// `N` values moving together along a [`Motion`], stepped by the render loop's `dt`
/// (the bar's pill widths, stripe, hovers and slots; they were springs). Retargeting
/// starts a new run from where the values are now; a motion of 0 ms snaps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween<const N: usize> {
    from: [f32; N],
    to: [f32; N],
    pos: [f32; N],
    t_ms: f32,
    motion: Motion,
}

impl<const N: usize> Tween<N> {
    /// Starts at `from` and heads for `to`; `from == to` is born at rest.
    pub fn new(from: [f32; N], to: [f32; N], motion: Motion) -> Self {
        let pos = if motion.ms <= 0.0 { to } else { from };
        Tween { from, to, pos, t_ms: 0.0, motion }
    }

    pub fn retarget(&mut self, to: [f32; N], motion: Motion) {
        *self = Tween::new(self.pos, to, motion);
    }

    pub fn snap(&mut self, to: [f32; N]) {
        *self = Tween::new(to, to, self.motion);
    }

    pub fn step(&mut self, dt: f32) {
        self.t_ms += dt * 1000.0;
        let ms = self.motion.ms as f32;
        if self.t_ms >= ms {
            self.pos = self.to;
            return;
        }
        let k = self.motion.curve.at((self.t_ms / ms) as f64) as f32;
        for i in 0..N {
            self.pos[i] = self.from[i] + (self.to[i] - self.from[i]) * k;
        }
    }

    pub fn settled(&self) -> bool {
        self.pos == self.to && (self.t_ms >= self.motion.ms as f32 || self.from == self.to)
    }

    pub fn pos(&self) -> [f32; N] {
        self.pos
    }

    pub fn target(&self) -> [f32; N] {
        self.to
    }
}

/// caelestia's workspace marker: the edge it moves toward leads, the other trails.
pub const M_LEAD: Motion = Motion { ms: 500.0, curve: DEFAULT_SPATIAL };
pub const M_TRAIL: Motion = Motion { ms: 750.0, curve: DEFAULT_SPATIAL };

/// A marker spanning `left..right` whose two edges ride separate tweens: when it moves
/// right the right edge leads and the left trails, and the other way round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    left: Tween<1>,
    right: Tween<1>,
}

impl Span {
    pub fn new(left: f32, right: f32) -> Self {
        Span { left: Tween::new([left], [left], M_LEAD), right: Tween::new([right], [right], M_LEAD) }
    }

    /// Head for `left..right`; `scale` stretches the durations (0 snaps).
    pub fn aim(&mut self, left: f32, right: f32, scale: f64) {
        let right_ward = left > self.left.target()[0];
        let (l, r) = if right_ward { (M_TRAIL, M_LEAD) } else { (M_LEAD, M_TRAIL) };
        self.left.retarget([left], l.scaled(scale));
        self.right.retarget([right], r.scaled(scale));
    }

    pub fn snap(&mut self, left: f32, right: f32) {
        self.left.snap([left]);
        self.right.snap([right]);
    }

    pub fn step(&mut self, dt: f32) {
        self.left.step(dt);
        self.right.step(dt);
    }

    pub fn settled(&self) -> bool {
        self.left.settled() && self.right.settled()
    }

    pub fn edges(&self) -> (f32, f32) {
        (self.left.pos()[0], self.right.pos()[0])
    }

    pub fn target(&self) -> (f32, f32) {
        (self.left.target()[0], self.right.target()[0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        for c in [STANDARD, EMPHASIZED, DEFAULT_SPATIAL, FAST_SPATIAL, SLOW_EFFECTS] {
            assert_eq!(c.at(0.0), 0.0);
            assert_eq!(c.at(1.0), 1.0);
        }
    }

    #[test]
    fn the_default_spatial_curve_overshoots() {
        let peak = (1..100).map(|i| DEFAULT_SPATIAL.at(i as f64 / 100.0)).fold(0.0f64, f64::max);
        assert!(peak > 1.01 && peak < 1.1, "{peak}");
    }

    #[test]
    fn emphasized_passes_through_its_joint() {
        assert!((EMPHASIZED.at(0.166666) - 0.4).abs() < 1e-3);
    }

    #[test]
    fn retargeting_starts_from_the_current_value() {
        let mut a = Anim::new(0.0, M_DEFAULT_SPATIAL);
        a.go(100.0, 0.0);
        let mid = a.at(250.0);
        a.go(0.0, 250.0);
        assert!((a.at(250.0) - mid).abs() < 1e-9);
        assert_eq!(a.at(750.0), 0.0);
        assert!(!a.running(750.0));
    }

    #[test]
    fn a_tween_runs_its_duration_and_lands_on_the_target() {
        let mut t = Tween::new([0.0], [100.0], M_STANDARD);
        assert!(!t.settled());
        t.step(0.2);
        assert!(t.pos()[0] > 0.0 && t.pos()[0] < 100.0 && !t.settled());
        t.step(0.3);
        assert_eq!(t.pos(), [100.0]);
        assert!(t.settled());
    }

    #[test]
    fn a_tween_retargets_from_where_it_is() {
        let mut t = Tween::new([0.0], [100.0], M_STANDARD);
        t.step(0.1);
        let mid = t.pos();
        t.retarget([0.0], M_STANDARD);
        assert_eq!(t.pos(), mid);
        assert!(!t.settled());
    }

    #[test]
    fn at_rest_is_settled_and_scale_zero_lands_in_one_step() {
        assert!(Tween::new([5.0], [5.0], M_STANDARD).settled());
        let mut t = Tween::new([0.0, 0.0], [10.0, 20.0], M_STANDARD);
        t.retarget([30.0, 40.0], M_STANDARD.scaled(0.0));
        assert_eq!(t.pos(), [30.0, 40.0]);
        assert!(t.settled());
    }

    #[test]
    fn the_leading_edge_of_a_marker_arrives_before_the_trailing_one() {
        let mut m = Span::new(0.0, 100.0);
        m.aim(200.0, 300.0, 1.0);
        m.step(0.55);
        let (l, r) = m.edges();
        assert!((r - 300.0).abs() < (l - 200.0).abs(), "{l} {r}");
        m.step(0.3);
        assert!(m.settled() && m.edges() == (200.0, 300.0));
        m.aim(0.0, 100.0, 1.0);
        m.step(0.55);
        let (l, r) = m.edges();
        assert!((l - 0.0).abs() < (r - 100.0).abs(), "{l} {r}");
        m.aim(5.0, 50.0, 0.0);
        assert!(m.settled() && m.edges() == (5.0, 50.0));
    }
}
