//! **The shapes the showcase cuts the desktop into** (ADR 0020). A figure is how far each of its rays goes
//! from the middle, so any figure turns into any other by moving its rays, and nothing crosses itself.

use std::f32::consts::TAU;

/// Rays in a figure: enough for the round end of a long pill.
pub const RAYS: usize = 480;
pub type Figure = Vec<f32>;

pub fn angle(i: usize) -> f32 {
    i as f32 / RAYS as f32 * TAU
}

fn polar(f: impl Fn(f32) -> f32) -> Figure {
    (0..RAYS).map(|i| f(angle(i))).collect()
}

/// The figure of everything `inside` says, seen from the middle.
fn seen(far: f32, inside: impl Fn(f32, f32) -> bool) -> Figure {
    polar(|t| {
        let (mut a, mut b) = (0.0, far);
        for _ in 0..22 {
            let m = (a + b) / 2.0;
            if inside(t.cos() * m, t.sin() * m) {
                a = m
            } else {
                b = m
            }
        }
        a
    })
}

/// A rounded box `w` by `h`.
pub fn plate(w: f32, h: f32, r: f32) -> Figure {
    let r = r.min(w / 2.0).min(h / 2.0);
    seen(w + h, |x, y| {
        let (a, b) = (x.abs() - w / 2.0, y.abs() - h / 2.0);
        let (c, d) = ((a + r).max(0.0), (b + r).max(0.0));
        a <= 0.0 && b <= 0.0 && c * c + d * d <= r * r + 1e-3
    })
}

/// How many desks have a figure of their own before they repeat.
pub const FIGURES: usize = 10;

/// The figure of desk `n`, about `r` from its middle.
pub fn of_desk(n: usize, r: f32) -> Figure {
    let gem = |n: f32, soft: f32, k: f32| {
        polar(move |t| {
            let w = TAU / n;
            let a = t.rem_euclid(w) - w / 2.0;
            let e = r * k * (w / 2.0).cos() / a.cos();
            let m = r * k * 0.93;
            // The nearer of the side and the circle, blended; taken against `m`, or the powers leave `f32`.
            m * (1.0 + (m / e).powf(soft)).powf(-1.0 / soft)
        })
    };
    match n % FIGURES {
        0 => polar(|t| r * (1.0 + 0.055 * (9.0 * t).cos())),
        1 => polar(|t| r * 0.94 * (0.9 + 0.3 * (2.0 * t).cos().abs().powf(1.5))),
        2 => polar(|t| r * 1.11 * (0.8 + 0.2 * (4.0 * t).cos().abs().powf(1.25))),
        3 => seen(r * 3.0, |x, y| {
            let (w, b, k) = (r * 0.815, r * 1.02, r * 0.2);
            x.abs() < w && y < b && (y > -k || x * x + (y + k) * (y + k) < w * w)
        }),
        4 => gem(6.0, 22.0, 1.08),
        5 => polar(|t| r * 0.985 * (1.0 + 0.1 * (5.0 * t - TAU * 0.75).cos())),
        6 => seen(r * 3.0, |x, y| {
            let (a, b) = (x * 0.82 + y * 0.57, y * 0.82 - x * 0.57);
            let l = (a.abs() - r * 0.61).max(0.0);
            l * l + b * b < (r * 0.637) * (r * 0.637)
        }),
        7 => polar(|t| r * (1.0 + 0.045 * (12.0 * t).cos())),
        8 => gem(4.0, 16.0, 1.26),
        _ => polar(|_| r * 0.99),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_figure_is_one_soft_shape_of_about_one_size() {
        for n in 0..FIGURES {
            let f = of_desk(n, 270.0);
            assert_eq!(f.len(), RAYS);
            assert!(f.iter().all(|r| (150.0..370.0).contains(r)), "{n}: {:?}", f.iter().cloned().fold(0.0, f32::max));
            assert!((0..RAYS).all(|i| (f[i] - f[(i + 1) % RAYS]).abs() < 12.0), "{n} has a spike");
        }
        assert!(of_desk(0, 270.0) != of_desk(1, 270.0) && of_desk(3, 1.0) == of_desk(13, 1.0));
    }

    #[test]
    fn a_plate_reaches_its_sides_and_not_its_corners() {
        let f = plate(640.0, 76.0, 38.0);
        assert!((f[0] - 320.0).abs() < 0.1 && (f[RAYS / 4] - 38.0).abs() < 0.1);
        let g = plate(200.0, 200.0, 40.0);
        assert!(g[RAYS / 8] < 141.0 && g[RAYS / 8] > 120.0);
    }
}
