//! **The visualiser's bars** (`.scratch/caelestia-shell/spec.md`, the Media tab): a block of
//! mono samples in, `N` bars of 0..1 out, log-spaced over 40 Hz - 16 kHz and smoothed like
//! cava (quick to rise, slower to fall). Pure: the samples arrive from the shell's loopback
//! capture (`shell::visualiser`).

use std::f32::consts::PI;

/// In-place radix-2 FFT. `re.len()` must be a power of two and equal `im.len()`.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    assert!(n.is_power_of_two() && im.len() == n, "fft of {n} samples");
    // Bit-reversal permutation.
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let (ws, wc) = (-2.0 * PI / len as f32).sin_cos();
        for start in (0..n).step_by(len) {
            let (mut wr, mut wi) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * wr - im[b] * wi, re[b] * wi + im[b] * wr);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                (wr, wi) = (wr * wc - wi * ws, wr * ws + wi * wc);
            }
        }
        len <<= 1;
    }
}

const LOW_HZ: f32 = 40.0;
const HIGH_HZ: f32 = 16_000.0;
/// The quietest level a bar shows, in dB below full scale; 0 dB is the top of the bar.
const FLOOR_DB: f32 = 70.0;
/// How far a rising bar moves toward its new level in one frame, and how much of a falling
/// bar is left after one.
const ATTACK: f32 = 0.6;
const DECAY: f32 = 0.85;

/// One bar's slice of the spectrum.
enum Band {
    /// FFT bins `lo..hi`; the bar is the loudest of them.
    Bins(usize, usize),
    /// A bar narrower than one bin: the windowed DTFT at its centre frequency, its cosines and
    /// sines (the window in them) made once - a `sin_cos` a sample was most of the block's cost.
    /// shortcut: one block size for every bar, so below ~250 Hz a tone spreads over the bars
    /// its window's main lobe covers; use a longer block for the bass (as cava does) if that shows.
    Centre(Vec<f32>, Vec<f32>),
}

pub struct Spectrum {
    size: usize,
    window: Vec<f32>,
    bands: Vec<Band>,
    bars: Vec<f32>,
}

/// The sum of products over the shorter of the two, eight lanes at a time.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sum = [0.0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            sum[i] += x[i] * y[i];
        }
    }
    let rest = a.len().min(b.len()) / 8 * 8;
    sum.iter().sum::<f32>() + a[rest..].iter().zip(&b[rest..]).map(|(x, y)| x * y).sum::<f32>()
}

impl Spectrum {
    /// `bars` bars over blocks of `size` samples (a power of two) at `rate` Hz.
    pub fn new(bars: usize, size: usize, rate: u32) -> Spectrum {
        let window: Vec<f32> = (0..size).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / size as f32).cos()).collect();
        let hz_per_bin = rate as f32 / size as f32;
        let edge = |i: usize| LOW_HZ * (HIGH_HZ / LOW_HZ).powf(i as f32 / bars as f32);
        let bands = (0..bars)
            .map(|i| {
                let (lo, hi) = (edge(i) / hz_per_bin, edge(i + 1) / hz_per_bin);
                let (a, b) = (lo.ceil() as usize, (hi.ceil() as usize).min(size / 2));
                if a < b {
                    return Band::Bins(a, b);
                }
                let f = (lo * hi).sqrt() / size as f32;
                let (cos, sin) = window
                    .iter()
                    .enumerate()
                    .map(|(t, w)| {
                        let (s, c) = (2.0 * PI * f * t as f32).sin_cos();
                        (w * c, w * s)
                    })
                    .unzip();
                Band::Centre(cos, sin)
            })
            .collect();
        Spectrum { size, window, bands, bars: vec![0.0; bars] }
    }

    /// Each bar's level for one block, unsmoothed: 0 at [`FLOOR_DB`] below full scale or
    /// quieter, 1 at a full-scale sine.
    pub fn levels(&self, mono: &[f32]) -> Vec<f32> {
        let n = self.size;
        let mut re: Vec<f32> = (0..n).map(|i| mono.get(i).copied().unwrap_or(0.0) * self.window[i]).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        // A sine of amplitude `a` peaks at a * n / 4 under a Hann window.
        let scale = 4.0 / n as f32;
        let level = |mag: f32| ((20.0 * (mag * scale).log10() + FLOOR_DB) / FLOOR_DB).clamp(0.0, 1.0);
        self.bands
            .iter()
            .map(|b| match b {
                // The loudest by its square: one root a bar instead of one a bin.
                Band::Bins(a, z) => level((*a..*z).map(|k| re[k] * re[k] + im[k] * im[k]).fold(0.0, f32::max).sqrt()),
                Band::Centre(cos, sin) => level(dot(mono, cos).hypot(dot(mono, sin))),
            })
            .collect()
    }

    /// One block in, the smoothed bars out.
    pub fn feed(&mut self, mono: &[f32]) -> &[f32] {
        let levels = self.levels(mono);
        for (bar, new) in self.bars.iter_mut().zip(levels) {
            *bar = if new >= *bar { *bar + (new - *bar) * ATTACK } else { (*bar * DECAY).max(new) };
            if *bar < 1e-3 {
                *bar = 0.0;
            }
        }
        &self.bars
    }

    pub fn bars(&self) -> &[f32] {
        &self.bars
    }
}
