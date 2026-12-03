//! **The frame's shape** (the frame shell, `.scratch/caelestia-shell/spec.md`): one
//! surface-coloured band around the whole monitor - thick on the left where the bar
//! stands and on top where the NiriWin bar stands, thin on the right and bottom - with a
//! rounded hole in the middle that the desktop shows through, and drawers that slide out
//! of the band into the hole, joined to it by concave fillets.
//!
//! caelestia draws this as one signed-distance field with a circular smooth union; this
//! module draws the same outline as geometry: every drawer is the part of its rectangle
//! that is inside the hole, its free corners rounded, and where one of its sides leaves
//! the band a quarter-circle fillet of radius `smoothing` turns the side into the band's
//! edge. The fillet shrinks with the drawer when less of it is out than the fillet is
//! deep, so a drawer begins as a small bump in the band and grows from there.
//!
//! Pure: rectangles in device pixels in, an [`Outline`] (path commands) out. The shell
//! turns an outline into Direct2D geometry.

/// A rectangle in device pixels, as left/top/right/bottom.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Box2 {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
}

impl Box2 {
    pub fn new(l: f32, t: f32, r: f32, b: f32) -> Box2 {
        Box2 { l, t, r, b }
    }
    pub fn w(&self) -> f32 {
        self.r - self.l
    }
    pub fn h(&self) -> f32 {
        self.b - self.t
    }
    pub fn is_empty(&self) -> bool {
        self.w() <= 0.5 || self.h() <= 0.5
    }
    pub fn intersect(&self, o: &Box2) -> Box2 {
        Box2 { l: self.l.max(o.l), t: self.t.max(o.t), r: self.r.min(o.r), b: self.b.min(o.b) }
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn grow(&self, d: f32) -> Box2 {
        Box2 { l: self.l - d, t: self.t - d, r: self.r + d, b: self.b + d }
    }
}

/// The frame's measurements on one monitor, in device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measure {
    /// The left band: caelestia's bar, 60 logical px.
    pub left: f32,
    /// The top band: the NiriWin bar's height, never thinner than `thickness`.
    pub top: f32,
    /// The right band: `border.thickness`, 10.
    pub thickness: f32,
    /// The bottom band; each rim has its own thickness.
    pub bottom: f32,
    /// The hole's corner radius: `border.rounding`, 25.
    pub rounding: f32,
    /// The fillet radius where a drawer meets the band: `border.smoothing`, 20.
    pub smoothing: f32,
    /// A drawer's free corner radius: `rounding.extraLarge`, 28.
    pub drawer_rounding: f32,
    /// Each hole corner's fused radius (top-left, top-right, bottom-right, bottom-left; 0 where
    /// the two edges are not both on), as [`fused_corners`] gives it with no drawers.
    pub corners: [f32; 4],
}

impl Measure {
    /// caelestia's defaults with the NiriWin bar's height on top, at `scale`.
    pub fn defaults(bar_height: f32, scale: f32) -> Measure {
        Measure {
            left: 60.0 * scale,
            top: (bar_height.max(10.0)) * scale,
            thickness: 10.0 * scale,
            bottom: 10.0 * scale,
            rounding: 25.0 * scale,
            smoothing: 20.0 * scale,
            drawer_rounding: 28.0 * scale,
            corners: [0.0; 4],
        }
    }

    /// The hole in a monitor of `w` x `h`.
    pub fn hole(&self, w: f32, h: f32) -> Box2 {
        Box2::new(self.left, self.top, w - self.thickness, h - self.bottom)
    }

    /// What each edge reserves from the work area: left, top, right, bottom.
    pub fn insets(&self) -> [f32; 4] {
        [self.left, self.top, self.thickness, self.bottom]
    }
}

/// One drawing command of an outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    Move(f32, f32),
    Line(f32, f32),
    /// A circular arc of radius `r` to the point; `cw` is clockwise on screen (y down).
    Arc { x: f32, y: f32, r: f32, cw: bool },
    Close,
}

pub type Outline = Vec<Cmd>;

/// A rounded rectangle, clockwise, as one closed figure.
pub fn rounded(o: &mut Outline, b: &Box2, radius: f32) {
    let r = radius.min(b.w() / 2.0).min(b.h() / 2.0).max(0.0);
    o.push(Cmd::Move(b.l + r, b.t));
    o.push(Cmd::Line(b.r - r, b.t));
    o.push(Cmd::Arc { x: b.r, y: b.t + r, r, cw: true });
    o.push(Cmd::Line(b.r, b.b - r));
    o.push(Cmd::Arc { x: b.r - r, y: b.b, r, cw: true });
    o.push(Cmd::Line(b.l + r, b.b));
    o.push(Cmd::Arc { x: b.l, y: b.b - r, r, cw: true });
    o.push(Cmd::Line(b.l, b.t + r));
    o.push(Cmd::Arc { x: b.l + r, y: b.t, r, cw: true });
    o.push(Cmd::Close);
}

/// Which sides of a drawer's visible rectangle lie on the hole's edge: top, right,
/// bottom, left.
pub fn attached(v: &Box2, hole: &Box2) -> [bool; 4] {
    const EPS: f32 = 0.5;
    [(v.t - hole.t).abs() < EPS, (v.r - hole.r).abs() < EPS, (v.b - hole.b).abs() < EPS, (v.l - hole.l).abs() < EPS]
}

/// **A drawer's outline**: `rect` is where the whole drawer is now (it may reach under
/// the band while it slides), clipped to the hole; the sides on the hole's edge are
/// joined to the band by fillets. `None` when nothing of it is out.
pub fn drawer(rect: &Box2, hole: &Box2, m: &Measure) -> Option<Outline> {
    let v = rect.intersect(hole);
    if v.is_empty() {
        return None;
    }
    let att = attached(&v, hole);
    // How deep the drawer is out, across each attached side.
    let depth = |side: usize| if side % 2 == 0 { v.h() } else { v.w() };
    let reach = |side: usize| -> f32 {
        if att[side] {
            m.smoothing.min(depth(side))
        } else {
            0.0
        }
    };
    // The fillet a junction gets is the attached side's.
    let mut free_r = m.drawer_rounding.min(v.w() / 2.0).min(v.h() / 2.0);
    // A drawer barely out has its free corners no rounder than it is deep past its fillet.
    for side in 0..4 {
        if att[side] {
            free_r = free_r.min((depth(side) - reach(side)).max(0.0));
        }
    }
    // Corners in clockwise order with their incoming and outgoing sides:
    // TL (left -> top), TR (top -> right), BR (right -> bottom), BL (bottom -> left).
    let corners = [(v.l, v.t, 3usize, 0usize), (v.r, v.t, 0, 1), (v.r, v.b, 1, 2), (v.l, v.b, 2, 3)];
    // The direction each side runs when walking clockwise, and its outward normal.
    let dir = |side: usize| -> (f32, f32) { [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)][side] };
    let out = |side: usize| -> (f32, f32) { [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)][side] };
    // How far into the band a band-side runs (enough to overlap it, not past the screen).
    let ext = m.thickness.min(m.bottom).min(m.top).min(m.left) * 0.5;
    let mut o: Outline = Vec::new();
    let mut first = true;
    let push_point = |o: &mut Outline, x: f32, y: f32, first: &mut bool| {
        if *first {
            o.push(Cmd::Move(x, y));
            *first = false;
        } else {
            o.push(Cmd::Line(x, y));
        }
    };
    let holes = hole_corners(hole);
    // A fillet heading into a fused corner closer than both radii: the two shrink in proportion.
    let near = |k: usize, r: f32| -> f32 {
        let gap = (corners[k].0 - holes[k].0).abs() + (corners[k].1 - holes[k].1).abs();
        shrink(gap, r, m.corners[k])
    };
    for (k, &(cx, cy, a, b)) in corners.iter().enumerate() {
        match (att[a], att[b]) {
            (false, false) => {
                // Convex corner of radius free_r.
                let (ax, ay) = dir(a);
                let (bx, by) = dir(b);
                let r = free_r;
                push_point(&mut o, cx - ax * r, cy - ay * r, &mut first);
                o.push(Cmd::Arc { x: cx + bx * r, y: cy + by * r, r, cw: true });
            }
            (false, true) => {
                // Walking free side `a` into the band edge `b` lies on: stop `r` short,
                // turn out along `b`'s line, then step into the band.
                let r = near(k, reach(b));
                let (ax, ay) = dir(a);
                let (nx, ny) = out(b);
                let (bx, by) = dir(b);
                push_point(&mut o, cx - ax * r, cy - ay * r, &mut first);
                // The arc ends on the band edge, `r` beyond the corner, against `b`'s run.
                let ex = cx - bx * r;
                let ey = cy - by * r;
                o.push(Cmd::Arc { x: ex, y: ey, r, cw: false });
                o.push(Cmd::Line(ex + nx * ext, ey + ny * ext));
            }
            (true, false) => {
                let r = near(k, reach(a));
                let (ax, ay) = dir(a);
                let (nx, ny) = out(a);
                let (bx, by) = dir(b);
                let sx = cx + ax * r;
                let sy = cy + ay * r;
                push_point(&mut o, sx + nx * ext, sy + ny * ext, &mut first);
                o.push(Cmd::Line(sx, sy));
                o.push(Cmd::Arc { x: cx + bx * r, y: cy + by * r, r, cw: false });
            }
            (true, true) => {
                let (na, ma) = out(a);
                let (nb, mb) = out(b);
                push_point(&mut o, cx + (na + nb) * ext, cy + (ma + mb) * ext, &mut first);
            }
        }
    }
    o.push(Cmd::Close);
    Some(o)
}

/// `r`'s share of `gap` when it and `other` would overlap there; `r` otherwise.
fn shrink(gap: f32, r: f32, other: f32) -> f32 {
    if other > 0.0 && gap < r + other {
        gap.max(0.0) * r / (r + other)
    } else {
        r
    }
}

/// The hole's corners: top-left, top-right, bottom-right, bottom-left.
fn hole_corners(h: &Box2) -> [(f32, f32); 4] {
    [(h.l, h.t), (h.r, h.t), (h.r, h.b), (h.l, h.b)]
}

/// Which corners of `hole` two edges that are on meet at (off the `screen`'s edge on both lines):
/// top-left, top-right, bottom-right, bottom-left.
pub fn fused(hole: &Box2, screen: &Box2) -> [bool; 4] {
    const EPS: f32 = 0.5;
    let on = [hole.t - screen.t > EPS, screen.r - hole.r > EPS, screen.b - hole.b > EPS, hole.l - screen.l > EPS];
    // Corner k sits between sides k-1 and k (top, right, bottom, left, clockwise).
    std::array::from_fn(|k| on[k] && on[(k + 3) % 4])
}

/// **The shell's fused corners**: where two edges that are on meet (the hole's corner is off the
/// `screen`'s on both lines) the corner is rounded by `m.rounding`; a drawer whose fillet would run
/// into that arc shrinks it in proportion (a drawer flush in the corner leaves none). Top-left,
/// top-right, bottom-right, bottom-left; 0 for a square corner.
pub fn fused_corners(hole: &Box2, screen: &Box2, m: &Measure, drawers: &[Box2]) -> [f32; 4] {
    let full = m.rounding.min(hole.w() / 2.0).min(hole.h() / 2.0).max(0.0);
    let mut out = fused(hole, screen).map(|f| if f { full } else { 0.0 });
    let holes = hole_corners(hole);
    for d in drawers {
        let v = d.intersect(hole);
        if v.is_empty() {
            continue;
        }
        let att = attached(&v, hole);
        let ends = hole_corners(&v);
        for k in 0..4 {
            // The sides through corner k: the one before it and the one after (clockwise).
            for side in [(k + 3) % 4, k] {
                if !att[side] || out[k] == 0.0 {
                    continue;
                }
                let depth = if side % 2 == 0 { v.h() } else { v.w() };
                let fillet = m.smoothing.min(depth);
                let gap = (ends[k].0 - holes[k].0).abs() + (ends[k].1 - holes[k].1).abs();
                out[k] = out[k].min(shrink(gap, full, fillet));
            }
        }
    }
    out
}

/// The part of a drawer's rectangle that catches the mouse: what is out, plus the band
/// behind it.
pub fn drawer_hit(rect: &Box2, hole: &Box2) -> Option<Box2> {
    let v = rect.intersect(hole);
    (!v.is_empty()).then_some(v)
}

/// Where a drawer stands for a reveal `shown` (0 hidden .. 1 out, overshooting past 1 on
/// a spatial curve): caelestia slides it from behind its edge by its own size plus 5.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

/// The drawer's rectangle, given where it rests fully out (`rest`, inside the hole and
/// touching `edge`) and how far it is out.
pub fn slid(rest: &Box2, edge: Edge, shown: f32, scale: f32) -> Box2 {
    // Past 1 (the spatial curve's overshoot) the drawer stays on its edge and grows at its
    // far side, as caelestia's panels grow in size; sliding it on would tear it off the band.
    if shown > 1.0 {
        let more = shown - 1.0;
        return match edge {
            Edge::Top => Box2::new(rest.l, rest.t, rest.r, rest.b + rest.h() * more),
            Edge::Bottom => Box2::new(rest.l, rest.t - rest.h() * more, rest.r, rest.b),
            Edge::Left => Box2::new(rest.l, rest.t, rest.r + rest.w() * more, rest.b),
            Edge::Right => Box2::new(rest.l - rest.w() * more, rest.t, rest.r, rest.b),
        };
    }
    let hide = 1.0 - shown;
    let gap = 5.0 * scale;
    match edge {
        Edge::Top => {
            let d = (rest.h() + gap) * hide;
            Box2::new(rest.l, rest.t - d, rest.r, rest.b - d)
        }
        Edge::Bottom => {
            let d = (rest.h() + gap) * hide;
            Box2::new(rest.l, rest.t + d, rest.r, rest.b + d)
        }
        Edge::Left => {
            let d = (rest.w() + gap) * hide;
            Box2::new(rest.l - d, rest.t, rest.r - d, rest.b)
        }
        Edge::Right => {
            let d = (rest.w() + gap) * hide;
            Box2::new(rest.l + d, rest.t, rest.r + d, rest.b)
        }
    }
}

/// How far a drawer's content is from its rest place when the drawer stands at `now`: it
/// follows the drawer's far side (the side away from `edge`).
pub fn content_offset(rest: &Box2, now: &Box2, edge: Edge) -> (f32, f32) {
    match edge {
        Edge::Top => (0.0, now.b - rest.b),
        Edge::Bottom => (0.0, now.t - rest.t),
        Edge::Left => (now.r - rest.r, 0.0),
        Edge::Right => (now.l - rest.l, 0.0),
    }
}

/// Where a drawer of `w` x `h` rests against `edge` of `hole`, centred on `along` (the
/// coordinate along the edge), kept inside the hole.
pub fn rest(hole: &Box2, edge: Edge, w: f32, h: f32, along: f32) -> Box2 {
    match edge {
        Edge::Top | Edge::Bottom => {
            let l = (along - w / 2.0).clamp(hole.l, (hole.r - w).max(hole.l));
            let t = if edge == Edge::Top { hole.t } else { hole.b - h };
            Box2::new(l, t, l + w, t + h)
        }
        Edge::Left | Edge::Right => {
            let t = (along - h / 2.0).clamp(hole.t, (hole.b - h).max(hole.t));
            let l = if edge == Edge::Left { hole.l } else { hole.r - w };
            Box2::new(l, t, l + w, t + h)
        }
    }
}

/// Whether a wheel turn at (`x`, `y`) on a `w` x `h` monitor is the volume (nearest the top
/// or left edge) rather than the brightness (nearest the bottom or right).
pub fn wheel_is_volume(x: f32, y: f32, w: f32, h: f32) -> bool {
    x.min(y) <= (w - x).min(h - y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_is_the_volume_top_and_left_and_the_brightness_bottom_and_right() {
        let (w, h) = (1920.0, 1080.0);
        assert!(wheel_is_volume(960.0, 10.0, w, h), "top bar");
        assert!(wheel_is_volume(30.0, 900.0, w, h), "left bar, low down");
        assert!(!wheel_is_volume(960.0, 1075.0, w, h), "bottom band");
        assert!(!wheel_is_volume(1915.0, 100.0, w, h), "right band, high up");
    }

    fn m() -> Measure {
        Measure::defaults(32.0, 1.0)
    }

    #[test]
    fn the_hole_is_inside_the_bands() {
        let h = m().hole(1920.0, 1080.0);
        assert_eq!(h, Box2::new(60.0, 32.0, 1910.0, 1070.0));
        assert_eq!(m().insets(), [60.0, 32.0, 10.0, 10.0]);
    }

    #[test]
    fn a_hidden_drawer_has_no_outline_and_a_shown_one_has_fillets() {
        let hole = m().hole(1920.0, 1080.0);
        let r = rest(&hole, Edge::Top, 860.0, 500.0, 960.0);
        assert_eq!(r.t, hole.t);
        assert!(drawer(&slid(&r, Edge::Top, 0.0, 1.0), &hole, &m()).is_none());
        let o = drawer(&slid(&r, Edge::Top, 1.0, 1.0), &hole, &m()).unwrap();
        let concave = o.iter().filter(|c| matches!(c, Cmd::Arc { cw: false, .. })).count();
        let convex = o.iter().filter(|c| matches!(c, Cmd::Arc { cw: true, .. })).count();
        assert_eq!((concave, convex), (2, 2));
    }

    #[test]
    fn an_overshooting_drawer_stays_on_its_edge_and_grows() {
        let hole = m().hole(1920.0, 1080.0);
        let top = rest(&hole, Edge::Top, 860.0, 500.0, 960.0);
        let s = slid(&top, Edge::Top, 1.1, 1.0);
        assert_eq!((s.t, s.b), (top.t, top.b + 50.0));
        assert_eq!(content_offset(&top, &s, Edge::Top), (0.0, 50.0));
        let right = rest(&hole, Edge::Right, 300.0, 200.0, 500.0);
        let s = slid(&right, Edge::Right, 1.1, 1.0);
        assert_eq!((s.l, s.r), (right.l - 30.0, right.r));
        assert_eq!(content_offset(&right, &s, Edge::Right), (-30.0, 0.0));
        let left = rest(&hole, Edge::Left, 300.0, 200.0, 500.0);
        assert_eq!(slid(&left, Edge::Left, 1.1, 1.0).l, left.l);
        let bottom = rest(&hole, Edge::Bottom, 300.0, 200.0, 500.0);
        assert_eq!(slid(&bottom, Edge::Bottom, 1.1, 1.0).b, bottom.b);
        // Below 1 the drawer slides whole, its content with it.
        let half = slid(&top, Edge::Top, 0.5, 1.0);
        assert_eq!(content_offset(&top, &half, Edge::Top), (0.0, half.t - top.t));
    }

    #[test]
    fn a_drawer_in_a_corner_joins_two_bands() {
        let hole = m().hole(1920.0, 1080.0);
        let r = Box2::new(hole.r - 430.0, hole.t, hole.r, hole.t + 200.0);
        let o = drawer(&r, &hole, &m()).unwrap();
        let concave = o.iter().filter(|c| matches!(c, Cmd::Arc { cw: false, .. })).count();
        let convex = o.iter().filter(|c| matches!(c, Cmd::Arc { cw: true, .. })).count();
        assert_eq!((concave, convex), (2, 1));
    }

    #[test]
    fn a_barely_shown_drawer_has_a_small_fillet() {
        let hole = m().hole(1920.0, 1080.0);
        let r = Box2::new(800.0, hole.t, 1100.0, hole.t + 6.0);
        let o = drawer(&r, &hole, &m()).unwrap();
        for c in o {
            if let Cmd::Arc { r, .. } = c {
                assert!(r <= 6.0 + 1e-3, "{r}");
            }
        }
    }

    fn fused() -> Measure {
        Measure { corners: [25.0; 4], ..m() }
    }

    fn arcs(o: &Outline) -> Vec<f32> {
        o.iter().filter_map(|c| if let Cmd::Arc { r, .. } = c { Some(*r) } else { None }).collect()
    }

    #[test]
    fn two_edges_that_are_on_fuse_their_corner_with_the_rounding() {
        let screen = Box2::new(0.0, 0.0, 1920.0, 1080.0);
        assert_eq!(fused_corners(&Box2::new(60.0, 32.0, 1920.0, 1080.0), &screen, &m(), &[]), [25.0, 0.0, 0.0, 0.0]);
        assert_eq!(fused_corners(&Box2::new(0.0, 32.0, 1910.0, 1080.0), &screen, &m(), &[]), [0.0, 25.0, 0.0, 0.0]);
        assert_eq!(fused_corners(&m().hole(1920.0, 1080.0), &screen, &m(), &[]), [25.0; 4]);
        assert_eq!(fused_corners(&Box2::new(0.0, 32.0, 1920.0, 1080.0), &screen, &m(), &[]), [0.0; 4], "one edge alone stays square");
    }

    #[test]
    fn a_drawer_near_a_fused_corner_shrinks_with_it() {
        let screen = Box2::new(0.0, 0.0, 1920.0, 1080.0);
        let hole = m().hole(1920.0, 1080.0);
        let at = |gap: f32| Box2::new(hole.l + gap, hole.t, hole.l + gap + 320.0, hole.t + 200.0);
        // Gap 40 < 25 + 20: both shrink in proportion and meet at one point.
        let c = fused_corners(&hole, &screen, &fused(), &[at(40.0)]);
        assert!((c[0] - 40.0 * 25.0 / 45.0).abs() < 1e-3, "{c:?}");
        assert_eq!(c[1], 25.0);
        let fillet = arcs(&drawer(&at(40.0), &hole, &fused()).unwrap());
        assert!(fillet.iter().any(|r| (r - 40.0 * 20.0 / 45.0).abs() < 1e-3), "{fillet:?}");
        // Far enough, both keep their radii.
        assert_eq!(fused_corners(&hole, &screen, &fused(), &[at(80.0)])[0], 25.0);
        assert_eq!(arcs(&drawer(&at(80.0), &hole, &fused()).unwrap()).iter().filter(|r| **r == 20.0).count(), 2);
        // Flush: the drawer fills the corner.
        assert_eq!(fused_corners(&hole, &screen, &fused(), &[at(0.0)])[0], 0.0);
    }
}
