//! The spring everything in the program travels on - the stand-ins it was written for,
//! and every other moving thing since ticket `look/15`. Lifted from the issue `09` bench,
//! which is where it was tuned by eye and where the failure mode it avoids was
//! demonstrated.
//!
//! One rule is load-bearing: **a retarget carries position and velocity**. Frequent
//! repeats of the same gesture are the normal case on a scrollable strip, and the two
//! naive answers both look wrong - restarting from the new start rectangle stutters,
//! and stacking a second interpolation on top of the first overshoots. komorebi has
//! exactly this bug and the bench put a switch on it so the difference could be seen
//! rather than argued about. "Ignore input while animating" is not an answer here.
//!
//! Four scalars per participant rather than one shared progress: a column that changes
//! width while the strip scrolls is two different motions, and a single interpolation
//! parameter cannot be retargeted without re-parameterising velocity into units it no
//! longer has.
//!
//! **Four things of the neighbouring product's are deliberately not ported** (ticket 36),
//! and this is the note that says so rather than an omission anybody has to rediscover:
//!
//! * **Easing curves.** A spring that carries position and velocity through a retarget
//!   does the thing easing cannot do at all, and a desktop where the same gesture repeats
//!   is nothing but retargets.
//! * **Window birth and death animations.** A window we did not create and cannot draw
//!   over has no frame of its own before it exists or after it is gone.
//! * **An epsilon knob.** The rest threshold below is half a pixel and two pixels a
//!   second - below what a window rectangle can express - so it is the end of the motion
//!   rather than a taste, and there is nothing there for a person to mean.
//! * **Shaders.** The whole GPU path is a single-colour fill under live DWM thumbnails,
//!   and nothing of ours can be drawn over a thumbnail at all (issue 09).

/// **The stiffness at `speed = 1`** - the default the whole knob is defined against,
/// and no longer the only value there is (ticket 36).
///
/// Measured, not guessed: at 220 a one-column scroll took 0.63 s and a stand-in leaving
/// the viewport 1.05 s, and a curtain that lingers a second after a keystroke is a
/// curtain the user is waiting for. At 900 the time constant is 33 ms and a one-column
/// move settles in ~0.31 s - fast enough that a parked window never approaches the ~1 s
/// freeze threshold of issue 05, slow enough to read as motion rather than a jump.
pub const STIFFNESS: f32 = 900.0;

/// Critical damping, and the shape of "no bounce at all": the integrator computes
/// `2*zeta*sqrt(k)` every step, so at `1.0` nothing can overshoot by construction.
pub const DAMPING_RATIO: f32 = 1.0;

/// The legal range of the `speed` knob, in the user's own units.
pub const SPEED: (f32, f32) = (0.25, 4.0);
/// The legal range of the `bounce` knob. `1.0` is the loosest motion that exists.
pub const BOUNCE: (f32, f32) = (0.0, 1.0);

/// **The one mapping from what a person means to what the integrator wants**, and the
/// whole of it: two user units in, a stiffness and a damping ratio out.
///
/// `speed` is squared because perceived speed is the reciprocal of the time constant and
/// the time constant is the reciprocal of the square root of the stiffness - so a knob
/// that reads "twice as fast" has to be four times the stiffness or it does not.
///
/// `bounce` costs damping rather than adding energy: `1 - 0.4*b` bottoms out at `0.6`,
/// which overshoots visibly and still settles. A never-settling oscillation therefore
/// **does not exist as a value** rather than being caught by validation - there is no
/// number in `BOUNCE` that reaches a ratio at or below zero, which is the assertion the
/// test at the foot of this file exists for. A raw damping ratio was rejected as a knob
/// for exactly the reason this function is not one: it makes the jamming value typable.
///
/// A duration in milliseconds is not a knob either: a spring has no duration. The same
/// stiffness gives 0.63 s for a column hop and 1.05 s for a flight off the viewport.
pub fn tuning(speed: f32, bounce: f32) -> (f32, f32) {
    (STIFFNESS * speed * speed, DAMPING_RATIO - 0.4 * bounce)
}

/// How much of `sqrt(k) * distance` - the most a critically damped spring may start with and never
/// pass its target - a gesture gives its picture at once. At 0.7 half the way takes 52 ms instead
/// of 93 (`speed = 0.6`), and a bounce overshoots by about 1 % more at most settings (4 at the loosest).
pub const LAUNCH: f32 = 0.7;

/// The longest step the integrator takes. A frame the OS stole (a rescan, a swap chain
/// stall) must not be able to explode the spring.
const MAX_SUB_STEP: f32 = 0.004;

/// Settled means both close enough and slow enough. Half a pixel is below what a
/// window rectangle can express, so this is the end of the motion, not a truncation.
const POS_EPS: f32 = 0.5;
const VEL_EPS: f32 = 2.0;

/// **The one integrator, generalized over its number of axes.** A rectangle is
/// `Spring<4>`; a hover tone, a card's height, a scroll offset and a switch's knob are
/// `Spring<1>`. Zero new mathematics and zero new retarget rules came with the type
/// parameter - a second integrator would be a second vocabulary for the same physics,
/// which is the same argument that kept easing curves out of this file.
///
/// The tuning travels with the spring rather than with the file: a retarget mid-flight
/// can be a different movement from the one that started it - a workspace switch on top
/// of a scroll - and the spring the picture is already on has to become that one.
///
/// Two behaviours every surface in the program depends on, stated here as properties of
/// the type rather than of any one of its users:
///
/// * **Interruption is a retarget carrying position and velocity** - neither "wait" nor
///   "start over". [`Spring::retarget`] touches the target and the tuning, nothing else.
/// * **A spring is born at rest, on its target** when constructed with `from == to`: it
///   reports [`settled`](Spring::settled) before it is ever stepped, so a surface's first
///   publication is not motion. Otherwise the bar flies in as eight pills from nowhere at
///   startup.
///
/// `POS_EPS` and `VEL_EPS` are in whatever units `pos` is in, and they are sized for
/// pixels. A quantity that is not pixels - a tone in `0..1` - is sprung in units where
/// half a unit is invisible; the thresholds are not a knob and do not become one.
#[derive(Clone, Copy, Debug)]
pub struct Spring<const N: usize> {
    pos: [f32; N],
    vel: [f32; N],
    target: [f32; N],
    /// Stiffness, from [`tuning`].
    k: f32,
    /// Damping ratio, from [`tuning`]. Never at or below zero, by construction.
    zeta: f32,
}

impl<const N: usize> Spring<N> {
    /// A fresh spring: it starts at rest where the thing it moves is now.
    pub fn new(from: [f32; N], to: [f32; N], tuning: (f32, f32)) -> Self {
        Spring {
            pos: from,
            vel: [0.0; N],
            target: to,
            k: tuning.0,
            zeta: tuning.1,
        }
    }

    /// A spring that starts already moving: a flick let go with speed.
    pub fn with_velocity(from: [f32; N], to: [f32; N], vel: [f32; N], tuning: (f32, f32)) -> Self {
        Spring { vel, ..Spring::new(from, to, tuning) }
    }

    /// **A gesture answered at once**: born at `from`, already going at [`LAUNCH`] of the fastest
    /// start critical damping holds without passing the target. From rest the first frames cross
    /// next to nothing, and that ease-in is what the eye calls lag.
    pub fn launched(from: [f32; N], to: [f32; N], tuning: (f32, f32)) -> Self {
        let mut s = Spring::new(from, from, tuning);
        s.relaunch(to, tuning);
        s
    }

    /// [`retarget`](Spring::retarget) by a gesture: the speed carries, and the way the target
    /// moved adds its own launch - so an aim repeated adds nothing, and a held key's presses add up.
    pub fn relaunch(&mut self, to: [f32; N], tuning: (f32, f32)) {
        let kick = tuning.0.sqrt() * LAUNCH;
        for i in 0..N {
            self.vel[i] += (to[i] - self.target[i]) * kick;
        }
        self.retarget(to, tuning);
    }

    /// How fast the spring is going this frame, in its own units per second.
    pub fn velocity(&self) -> [f32; N] {
        self.vel
    }

    /// Aim somewhere else from wherever this spring is and however fast it is going.
    ///
    /// The carried speed towards the new target is capped at `sqrt(k) * distance`: faster
    /// than that, even critical damping flies past the target and comes back, and a held
    /// key at the strip's end turned that into a swing of hundreds of pixels. Below the
    /// cap - every retarget with ground still to cover - the velocity carries untouched.
    pub fn retarget(&mut self, to: [f32; N], tuning: (f32, f32)) {
        self.target = to;
        self.k = tuning.0;
        self.zeta = tuning.1;
        let omega = self.k.sqrt();
        for i in 0..N {
            let err = to[i] - self.pos[i];
            let cap = omega * err.abs();
            if self.vel[i] * err >= 0.0 && self.vel[i].abs() > cap {
                self.vel[i] = cap.copysign(self.vel[i]);
            }
        }
    }

    /// [`retarget`](Spring::retarget) only when the target actually moves: a hint repeated
    /// for a flight under way must not reset its tuning.
    pub fn aim(&mut self, to: [f32; N], tuning: (f32, f32)) {
        if self.target != to {
            self.retarget(to, tuning);
        }
    }

    pub fn step(&mut self, dt: f32) {
        let steps = ((dt / MAX_SUB_STEP).ceil() as i32).clamp(1, 16);
        let h = dt / steps as f32;
        let damping = 2.0 * self.zeta * self.k.sqrt();
        for _ in 0..steps {
            for i in 0..N {
                let a = self.k * (self.target[i] - self.pos[i]) - damping * self.vel[i];
                self.vel[i] += a * h;
                self.pos[i] += self.vel[i] * h;
            }
        }
        // At rest is *on* the target: a spring that stopped half a pixel short drew a
        // stand-in one pixel off the window's real place (audit F-ANIM-1).
        if self.settled() {
            self.pos = self.target;
            self.vel = [0.0; N];
        }
    }

    /// **Reconfiguration snaps.** A DPI change, a monitor arriving, a resolution change
    /// - retarget and declare settled in the same instant, rather than showing an
    /// interpolation between two coordinate systems, which means nothing. Unlike
    /// [`retarget`](Spring::retarget), velocity does not carry: there is no gesture here
    /// for it to carry the feel of.
    pub fn snap(&mut self, to: [f32; N]) {
        self.pos = to;
        self.vel = [0.0; N];
        self.target = to;
    }

    pub fn settled(&self) -> bool {
        (0..N).all(|i| {
            (self.target[i] - self.pos[i]).abs() < POS_EPS && self.vel[i].abs() < VEL_EPS
        })
    }

    /// Where the spring is this frame, in its own units.
    pub fn pos(&self) -> [f32; N] {
        self.pos
    }

    /// Where the spring is headed. Exposed so a caller that recomputes its target every
    /// frame (the bar's pill widths, `look/20`) can retarget only when it actually
    /// changed, rather than paying a fresh accessibility read on every repaint.
    pub fn target(&self) -> [f32; N] {
        self.target
    }
}

impl Spring<4> {
    /// The rectangle to draw this frame, as whole pixels.
    pub fn rect(&self) -> (i32, i32, i32, i32) {
        (
            self.pos[0].round() as i32,
            self.pos[1].round() as i32,
            self.pos[2].round() as i32,
            self.pos[3].round() as i32,
        )
    }
}

/// **An opacity byte on a spring**, as DWM takes it (`0..=255`): one way to ease it, aimed or
/// snapped, for everything that fades.
pub struct Fade(Spring<1>);

impl Fade {
    /// At rest on `byte`.
    pub fn at(byte: f32) -> Self {
        Fade(Spring::new([byte], [byte], (1.0, 1.0)))
    }

    /// Starts at `from` and eases to `to`.
    pub fn from_to(from: f32, to: f32, tuning: (f32, f32)) -> Self {
        Fade(Spring::new([from], [to], tuning))
    }

    /// Ease towards `to` (a repeated aim keeps the flight under way); with `animate` off, be there.
    pub fn aim(&mut self, to: f32, animate: bool, tuning: (f32, f32)) {
        match animate {
            true => self.0.aim([to], tuning),
            false => self.0.snap([to]),
        }
    }

    pub fn snap(&mut self, to: f32) {
        self.0.snap([to]);
    }

    pub fn step(&mut self, dt: f32) {
        self.0.step(dt);
    }

    pub fn settled(&self) -> bool {
        self.0.settled()
    }

    pub fn target(&self) -> f32 {
        self.0.target()[0]
    }

    /// This frame's byte, never above `cap`: a bouncy tuning overshoots the spring and DWM's byte
    /// cannot, and a click-through surface stays under [`crate::shell::overlay`]'s 254.
    pub fn byte(&self, cap: u8) -> u8 {
        self.0.pos()[0].round().clamp(0.0, cap as f32) as u8
    }
}

/// **The insert hint's motion**: its rectangle rides a spring from place to place, and its
/// alpha a [`Fade`] in and out, so nothing appears or goes in a single frame. With
/// animations off both snap. It is on screen from its first aim until it has faded out.
pub struct HintGlide {
    pos: Spring<4>,
    fade: Fade,
    shown: bool,
}

impl HintGlide {
    pub fn new() -> Self {
        HintGlide { pos: Spring::new([0.0; 4], [0.0; 4], (1.0, 1.0)), fade: Fade::at(0.0), shown: false }
    }

    /// Aim at `rect` (`None`: go). A hint that was not on screen appears where it is, fading in.
    pub fn aim(&mut self, rect: Option<[f32; 4]>, animate: bool, glide: (f32, f32), fade: (f32, f32)) {
        match rect {
            Some(r) => {
                // From a place barely seen (still under half its fade-in) there is nothing to glide
                // from: the seam under a frame about to lift grew across the screen into the column.
                match self.shown && animate && self.fade.byte(255) >= 128 {
                    true => self.pos.retarget(r, glide),
                    false => self.pos.snap(r),
                }
                if !self.shown {
                    self.fade.snap(0.0);
                }
                self.shown = true;
                self.fade.aim(255.0, animate, fade);
            }
            None => self.fade.aim(0.0, animate, fade),
        }
        self.settle();
    }

    pub fn step(&mut self, dt: f32) {
        self.pos.step(dt);
        self.fade.step(dt);
        self.settle();
    }

    /// Faded all the way out and still wanted out: off the screen.
    fn settle(&mut self) {
        if self.fade.target() == 0.0 && self.fade.settled() {
            self.shown = false;
        }
    }

    pub fn moving(&self) -> bool {
        self.shown && !(self.pos.settled() && self.fade.settled())
    }

    /// Where and how opaque (at most `cap`), this frame; `None` when it is not on screen.
    pub fn view(&self, cap: u8) -> Option<((i32, i32, i32, i32), u8)> {
        self.shown.then(|| (self.pos.rect(), self.fade.byte(cap)))
    }
}

/// **The carried picture's motion**: its size shrinks on a spring from the window's own, and
/// its opacity eases on a [`Fade`] - from fully opaque at the lift to the target, and between
/// targets on a flip. With animations off both are instant.
pub struct ThumbGlide {
    size: Spring<2>,
    fade: Fade,
}

impl ThumbGlide {
    /// The lift: opaque at `from`, shrinking to `to` while easing to `opacity`.
    pub fn lift(from: [f32; 2], to: [f32; 2], opacity: f32, animate: bool, glide: (f32, f32), fade: (f32, f32)) -> Self {
        match animate {
            true => ThumbGlide { size: Spring::new(from, to, glide), fade: Fade::from_to(255.0, opacity, fade) },
            false => ThumbGlide { size: Spring::new(to, to, glide), fade: Fade::at(opacity) },
        }
    }

    pub fn aim(&mut self, to: [f32; 2], opacity: f32, animate: bool, glide: (f32, f32), fade: (f32, f32)) {
        match animate {
            true => self.size.aim(to, glide),
            false => self.size.snap(to),
        }
        self.fade.aim(opacity, animate, fade);
    }

    pub fn step(&mut self, dt: f32) {
        self.size.step(dt);
        self.fade.step(dt);
    }

    pub fn size(&self) -> [f32; 2] {
        self.size.pos()
    }

    pub fn opacity(&self) -> u8 {
        self.fade.byte(255)
    }

    /// The size is still springing. The dress is a separate surface resized a frame behind the
    /// picture, so it is drawn only once the size holds still.
    pub fn resizing(&self) -> bool {
        !self.size.settled()
    }

    /// A flight into the strip: eased to opaque on the way, so the window it hands over to is no jump.
    pub fn land(&mut self, animate: bool, fade: (f32, f32)) {
        self.fade.aim(255.0, animate, fade);
    }
}

/// A withdrawn picture held this long at most for a window that never comes back.
pub const LEAVE_DEADLINE_MS: f32 = 600.0;

/// **A withdrawn picture leaves only after its window is back**: it holds while the window is
/// still hidden, then a few frames more for the window, just un-layered, to be composed. Gone
/// first, it left a bare desktop for as long as the move loop kept the window hidden (390 ms).
#[derive(Default)]
pub struct ThumbLeave {
    waited_ms: f32,
    shown_frames: u32,
}

impl ThumbLeave {
    /// One frame on; `true`: the picture may go now.
    pub fn step(&mut self, window_hidden: bool, dt_ms: f32) -> bool {
        self.waited_ms += dt_ms;
        self.shown_frames = if window_hidden { 0 } else { self.shown_frames + 1 };
        self.shown_frames > 3 || self.waited_ms >= LEAVE_DEADLINE_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CRITICAL: (f32, f32) = (STIFFNESS, DAMPING_RATIO);

    /// The check the whole file exists for: it converges, and a retarget mid-flight
    /// does not restart from a standstill.
    #[test]
    fn converges_and_carries_velocity_through_a_retarget() {
        let mut s = Spring::new([0.0, 0.0, 100.0, 100.0], [500.0, 0.0, 100.0, 100.0], CRITICAL);
        for _ in 0..600 {
            s.step(1.0 / 120.0);
        }
        assert!(s.settled(), "a spring left alone must settle");
        assert!((s.rect().0 - 500).abs() <= 1);

        let mut s = Spring::new([0.0, 0.0, 100.0, 100.0], [500.0, 0.0, 100.0, 100.0], CRITICAL);
        for _ in 0..10 {
            s.step(1.0 / 120.0);
        }
        let moving = s.vel[0];
        assert!(moving > 0.0);
        s.retarget([900.0, 0.0, 100.0, 100.0], CRITICAL);
        assert_eq!(s.vel[0], moving, "a retarget must not zero the velocity");
        assert!(!s.settled());
    }

    /// **A retarget just ahead of a fast spring does not fly past it.** A held key lands
    /// each repeat while the strip is still at speed; at the strip's end the last target
    /// is a few pixels away and the carried velocity swung the picture hundreds of pixels
    /// past it and back (recorded at 24.6 s and 25.5 s of the scroll video).
    #[test]
    fn a_retarget_close_ahead_of_a_fast_spring_does_not_overshoot() {
        let mut s = Spring::new([0.0], [1000.0], CRITICAL);
        for _ in 0..10 {
            s.step(1.0 / 120.0);
        }
        let near = s.pos()[0] + 50.0;
        assert!(s.vel[0] > STIFFNESS.sqrt() * 50.0, "the spring must be faster than the gap allows");
        s.retarget([near], CRITICAL);
        assert!(s.vel[0] > 0.0, "it still carries its motion forward");
        for _ in 0..600 {
            s.step(1.0 / 120.0);
            assert!(s.pos()[0] <= near + POS_EPS, "overshot to {}", s.pos()[0]);
        }
        assert!(s.settled());
    }

    /// **A gesture's first frame already moves, and nothing is paid for it**: half the way in under
    /// two thirds of the time, no overshoot without a bounce, no later landing.
    #[test]
    fn a_launched_spring_answers_sooner_and_never_passes_the_target() {
        let run = |mut s: Spring<1>| {
            let (mut half, mut end, mut peak) = (0, 0, 0.0f32);
            for frame in 1..=600 {
                s.step(1.0 / 240.0);
                peak = peak.max(s.pos()[0]);
                if half == 0 && s.pos()[0] >= 500.0 {
                    half = frame;
                }
                if end == 0 && s.settled() {
                    end = frame;
                }
            }
            (half, end, peak)
        };
        let (rest, going) = (run(Spring::new([0.0], [1000.0], CRITICAL)), run(Spring::launched([0.0], [1000.0], CRITICAL)));
        assert!(going.0 * 3 <= rest.0 * 2, "half way after {} frames, {} from rest", going.0, rest.0);
        assert!(going.1 <= rest.1, "it lands no later: {} and {}", going.1, rest.1);
        assert!(going.2 <= 1000.0 + POS_EPS, "overshot to {}", going.2);
    }

    /// An aim repeated is not a gesture, and one on the heels of another adds to its speed.
    #[test]
    fn a_relaunch_adds_only_what_the_target_moved() {
        let mut s = Spring::launched([0.0], [500.0], CRITICAL);
        s.step(1.0 / 120.0);
        let v = s.vel[0];
        s.relaunch([500.0], CRITICAL);
        assert_eq!(s.vel[0], v, "the same target: nothing new was asked");
        s.relaunch([900.0], CRITICAL);
        assert!(s.vel[0] > v, "a second press is felt at once");
        while !s.settled() {
            s.step(1.0 / 120.0);
            assert!(s.pos()[0] <= 900.0 + POS_EPS, "overshot to {}", s.pos()[0]);
        }
    }

    /// **The generalization, asserted as the thing it claims to be**: one integrator, not
    /// two. A scalar and a rectangle driven by the same numbers agree frame for frame,
    /// across a retarget mid-flight, to the last bit - so a hover tone and a stand-in are
    /// the same physics and there is no second vocabulary to learn or to keep in step.
    #[test]
    fn a_scalar_and_a_rectangle_retarget_identically() {
        let mut one = Spring::new([0.0], [500.0], CRITICAL);
        let mut four = Spring::new([0.0, 7.0, 100.0, 100.0], [500.0, 7.0, 100.0, 100.0], CRITICAL);
        for frame in 0..600 {
            one.step(1.0 / 120.0);
            four.step(1.0 / 120.0);
            if frame == 10 {
                // The interruption, on both at once and from mid-flight.
                assert!(one.vel[0] > 0.0, "the retarget must land on a moving spring");
                let carried = one.vel[0];
                one.retarget([900.0], CRITICAL);
                four.retarget([900.0, 7.0, 100.0, 100.0], CRITICAL);
                assert_eq!(one.vel[0], carried, "a retarget carries the velocity");
                assert_eq!(four.vel[0], carried);
            }
            assert_eq!(
                one.pos(),
                [four.pos()[0]],
                "frame {frame}: one axis of four is one axis"
            );
            assert_eq!(one.vel[0], four.vel[0]);
            assert_eq!(one.settled(), four.settled());
        }
        assert!(one.settled() && four.settled());
    }

    /// **A surface's first publication is not motion.** The bar does not fly in as eight
    /// pills from nowhere at startup, and the property that guarantees it belongs to the
    /// type rather than to the bar: born on its target, a spring is already settled and
    /// has nowhere to travel.
    #[test]
    fn a_spring_born_on_its_target_is_settled_before_it_is_stepped() {
        let at_rest = Spring::new([320.0], [320.0], CRITICAL);
        assert!(at_rest.settled(), "born on its target is born at rest");
        assert_eq!(at_rest.pos(), [320.0]);

        let mut at_rest = Spring::new([10.0, 20.0, 30.0, 40.0], [10.0, 20.0, 30.0, 40.0], CRITICAL);
        assert!(at_rest.settled());
        at_rest.step(1.0 / 120.0);
        assert_eq!(at_rest.rect(), (10, 20, 30, 40), "and does not drift off it");
    }

    /// **Reconfiguration snaps.** A spring mid-flight that is snapped lands exactly on
    /// the new target, at rest, with no memory of the velocity it carried - the property
    /// that keeps a DPI change or a monitor arriving from being shown as motion between
    /// two coordinate systems.
    #[test]
    fn a_snap_lands_at_rest_with_no_carried_velocity() {
        let mut s = Spring::new([0.0, 0.0, 100.0, 100.0], [500.0, 0.0, 100.0, 100.0], CRITICAL);
        for _ in 0..10 {
            s.step(1.0 / 120.0);
        }
        assert!(s.vel[0] > 0.0, "the spring must be moving before the snap");
        s.snap([200.0, 50.0, 80.0, 80.0]);
        assert!(s.settled(), "a snap declares settled in the same instant");
        assert_eq!(s.pos(), [200.0, 50.0, 80.0, 80.0]);
        assert_eq!(s.vel, [0.0; 4], "a snap carries no velocity, unlike a retarget");
        s.step(1.0 / 120.0);
        assert_eq!(s.pos(), [200.0, 50.0, 80.0, 80.0], "and does not drift off it");
    }

    /// **The knobs, as a pure function, across the whole legal range.** The one
    /// assertion that has to hold everywhere: no value a person can type produces a
    /// damping ratio at or below zero, because that ratio is an oscillation that never
    /// stops and there is no rest threshold that can save a program from it.
    #[test]
    fn no_legal_pair_of_knobs_can_jam_the_spring() {
        let mut steps = 0;
        for i in 0..=16 {
            let speed = SPEED.0 + (SPEED.1 - SPEED.0) * i as f32 / 16.0;
            for j in 0..=16 {
                let bounce = BOUNCE.0 + (BOUNCE.1 - BOUNCE.0) * j as f32 / 16.0;
                let (k, zeta) = tuning(speed, bounce);
                assert!(k > 0.0, "speed {speed} gave stiffness {k}");
                assert!(zeta >= 0.6, "bounce {bounce} gave damping ratio {zeta}");
                steps += 1;
            }
        }
        assert_eq!(steps, 17 * 17);

        // The two ends of `speed`, stated as the mapping and not as a shape: four
        // times the stiffness for twice the knob.
        assert_eq!(tuning(1.0, 0.0), (STIFFNESS, 1.0));
        assert_eq!(tuning(2.0, 0.0).0, 4.0 * STIFFNESS);
        assert_eq!(tuning(SPEED.0, 0.0).0, STIFFNESS / 16.0);
        assert_eq!(tuning(1.0, 1.0).1, 0.6);
    }

    /// Bounce overshoots, and still settles. Both halves matter: the first is what the
    /// knob is for, the second is what makes it safe to expose.
    #[test]
    fn the_loosest_legal_bounce_overshoots_and_still_settles() {
        let t = tuning(1.0, BOUNCE.1);
        let mut s = Spring::new([0.0, 0.0, 100.0, 100.0], [500.0, 0.0, 100.0, 100.0], t);
        let mut past = false;
        for _ in 0..600 {
            s.step(1.0 / 120.0);
            past |= s.pos[0] > 500.0;
        }
        assert!(past, "a bounce of 1 must cross its target");
        assert!(s.settled(), "and still come to rest");
        assert!((s.rect().0 - 500).abs() <= 1);

        // And the other end of the same knob does not: critical damping cannot
        // overshoot, which is why "no bounce" needs no separate switch.
        let mut s = Spring::new([0.0, 0.0, 100.0, 100.0], [500.0, 0.0, 100.0, 100.0], CRITICAL);
        for _ in 0..600 {
            s.step(1.0 / 120.0);
            assert!(s.pos[0] <= 500.0, "critical damping never overshoots");
        }
    }
}
