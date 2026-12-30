//! The renderer's beat: when the next frame is pushed and which presentation time its
//! springs are evaluated at. Pure arithmetic in performance-counter ticks; the shell
//! reads the compositor's clock and sleeps, this file only decides.
//!
//! A frame loop capped by a sleep lands its updates wherever the sleep ended, so the
//! compositor took one update in some refreshes, two in others and none in a few - the
//! recorded scroll froze for a frame mid-flight and then jumped twice as far. On the
//! compositor's own grid every frame is the same whole number of refreshes long.

/// The shortest frame the renderer produces, in seconds: every refresh up to 250 Hz. A faster
/// panel is served every second (third, ...) refresh, so frames stay even. A step takes a tenth
/// of a 240 Hz refresh; one that misses its refresh lasts two, the frame every step was before.
pub const MIN_FRAME_S: f64 = 0.0039;

/// How many refreshes one frame spans on a panel whose refresh lasts `period` ticks.
pub fn stride(period: i64, freq: i64) -> i64 {
    let min = (MIN_FRAME_S * freq as f64).ceil() as i64;
    ((min + period - 1) / period).max(1)
}

/// The presentation time (a vblank) the next frame is evaluated at. The loop wakes half a
/// refresh before it - as far from either composition boundary as there is - but a frame
/// whose work ran past that wake still keeps the vblank while a quarter refresh is left;
/// the vblank must also not be before `after` (the previous frame's presentation plus one
/// stride, or `i64::MIN` when nothing was moving).
pub fn next_present(now: i64, vblank: i64, period: i64, after: i64) -> i64 {
    let earliest = (now + period / 4).max(after);
    vblank - (vblank - earliest).div_euclid(period) * period
}

/// The next frame's presentation time: on DWM's grid at the start of an episode, then
/// `stride` refreshes after the previous frame for as long as the motion lasts.
pub fn next_frame(now: i64, vblank: i64, period: i64, stride: i64, prev: Option<i64>) -> i64 {
    match prev {
        Some(p) => next_present(now, p, period, p + stride * period),
        None => next_present(now, vblank, period, i64::MIN),
    }
}

/// **The one minute detector of the shell**: told the wall clock's minute each pass, it
/// says `true` once per new minute (and on the first call), so no surface keeps its own.
#[derive(Default)]
pub struct Minute(Option<u64>);

impl Minute {
    pub const fn new() -> Self {
        Minute(None)
    }

    pub fn crossed(&mut self, minute: u64) -> bool {
        self.0.replace(minute) != Some(minute)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: i64 = 100;

    #[test]
    fn a_quarter_refresh_is_kept_and_the_vblank_is_on_the_grid() {
        assert_eq!(next_present(1000, 1000, P, i64::MIN), 1100);
        assert_eq!(next_present(1074, 1000, P, i64::MIN), 1100);
        assert_eq!(next_present(1076, 1000, P, i64::MIN), 1200);
        // A last vblank long gone, and one the compositor reports slightly ahead.
        assert_eq!(next_present(12345, 0, P, i64::MIN), 12400);
        assert_eq!(next_present(1000, 1080, P, i64::MIN), 1080);
    }

    #[test]
    fn a_frame_is_never_shorter_than_its_stride() {
        assert_eq!(next_present(1000, 1000, P, 1300), 1300);
        assert_eq!(next_present(1000, 1000, P, 1250), 1300);
    }

    #[test]
    fn fast_panels_are_served_every_nth_refresh() {
        let freq = 10_000_000;
        assert_eq!(stride(166_667, freq), 1, "60 Hz");
        assert_eq!(stride(69_444, freq), 1, "144 Hz");
        assert_eq!(stride(41_667, freq), 1, "240 Hz");
        assert_eq!(stride(27_778, freq), 2, "360 Hz");
        assert_eq!(stride(20_833, freq), 2, "480 Hz");
    }

    /// **A frame whose work ran past its wake keeps its vblank.** Skipping a whole stride
    /// for a fraction of a millisecond dropped the renderer from 120 to ~100 fps on a
    /// 240 Hz panel - every fifth frame twice as long, a judder in the recording.
    #[test]
    fn work_past_the_wake_keeps_the_vblank() {
        let (prev, stride) = (1000, 2);
        let wake = prev + stride * P - P / 2;
        let next = next_present(wake + P / 5, 0, P, prev + stride * P);
        assert_eq!(next, prev + stride * P);
    }

    /// **Two panels, two vblank phases.** DWM's last vblank came from either of two
    /// unsynchronised 240 Hz monitors; re-anchoring every frame on it added a random part
    /// of a refresh to each one - 2.42 refreshes a frame on the log, not 2.
    #[test]
    fn a_moving_beat_keeps_its_own_phase() {
        let prev = 1000;
        for other_phase in [1037, 1063, 1099] {
            let now = prev + 2 * P - P / 2 + 10;
            assert_eq!(next_frame(now, other_phase, P, 2, Some(prev)), prev + 2 * P, "vblank at {other_phase}");
        }
        // Late past the vblank itself: the next whole refresh on the same phase.
        assert_eq!(next_frame(prev + 2 * P, 1063, P, 2, Some(prev)), prev + 3 * P);
    }

    /// The property the beat exists for: a loop that wakes late by anything under half a
    /// refresh still presents every frame exactly one stride after the last.
    #[test]
    fn late_wakes_do_not_make_frames_uneven() {
        let (vblank, stride) = (0, 2);
        let mut last = next_present(0, vblank, P, i64::MIN);
        for late in [0, 49, 13, 31, 0, 44, 7] {
            let now = last - P / 2 + late;
            let next = next_present(now, vblank, P, last + stride * P);
            assert_eq!(next - last, stride * P, "late by {late}");
            last = next;
        }
    }

    #[test]
    fn a_minute_boundary_is_detected_once() {
        let mut m = Minute::new();
        assert!(m.crossed(600));
        assert!(!m.crossed(600));
        assert!(m.crossed(601));
        assert!(!m.crossed(601));
    }
}
