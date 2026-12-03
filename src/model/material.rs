//! **Material 3 colour for the frame shell** (`.scratch/caelestia-shell/spec.md`): the HCT
//! colour space (CAM16 hue and chroma, CIE L* tone), tonal palettes, the dynamic-scheme
//! variants caelestia's `scheme` command offers, and the source colour picked out of a
//! wallpaper. A port of Google's *material-color-utilities* algorithms, pure: numbers in,
//! numbers out, nothing here knows a window.
//!
//! Colours are `0x00RRGGBB` (`u32`), the program's usual form; alpha is the caller's.
//!
//! Precision: the HCT solver is the iterative one (binary search on CAM16 J, then on
//! chroma) rather than the newer analytic solver. It lands within a unit of the analytic
//! answer, and a scheme is solved once per change of wallpaper or variant, never per frame.

use std::f64::consts::PI;

// ------------------------------------------------------------------ colour math

fn red(c: u32) -> u32 {
    (c >> 16) & 0xFF
}
fn green(c: u32) -> u32 {
    (c >> 8) & 0xFF
}
fn blue(c: u32) -> u32 {
    c & 0xFF
}

fn rgb(r: u32, g: u32, b: u32) -> u32 {
    (r.min(255) << 16) | (g.min(255) << 8) | b.min(255)
}

/// An sRGB channel (0..=255) as linear light, 0..100.
fn linearized(c: u32) -> f64 {
    let n = c as f64 / 255.0;
    if n <= 0.040449936 {
        n / 12.92 * 100.0
    } else {
        ((n + 0.055) / 1.055).powf(2.4) * 100.0
    }
}

/// Linear light 0..100 back to an sRGB channel, clamped.
fn delinearized(c: f64) -> u32 {
    let n = c / 100.0;
    let d = if n <= 0.0031308 { n * 12.92 } else { 1.055 * n.powf(1.0 / 2.4) - 0.055 };
    (d * 255.0).round().clamp(0.0, 255.0) as u32
}

const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.41233895, 0.35762064, 0.18051042],
    [0.2126, 0.7152, 0.0722],
    [0.01932141, 0.11916382, 0.95034478],
];
const XYZ_TO_SRGB: [[f64; 3]; 3] = [
    [3.2413774792388685, -1.5376652402851851, -0.49885366846268053],
    [-0.9691452513005321, 1.8758853451067872, 0.04156585616912061],
    [0.05562093689691305, -0.20395524564742123, 1.0571799111220335],
];
const WHITE_D65: [f64; 3] = [95.047, 100.0, 108.883];

fn xyz(c: u32) -> [f64; 3] {
    let l = [linearized(red(c)), linearized(green(c)), linearized(blue(c))];
    let m = SRGB_TO_XYZ;
    [
        m[0][0] * l[0] + m[0][1] * l[1] + m[0][2] * l[2],
        m[1][0] * l[0] + m[1][1] * l[1] + m[1][2] * l[2],
        m[2][0] * l[0] + m[2][1] * l[1] + m[2][2] * l[2],
    ]
}

fn from_xyz(x: f64, y: f64, z: f64) -> u32 {
    let m = XYZ_TO_SRGB;
    let r = m[0][0] * x + m[0][1] * y + m[0][2] * z;
    let g = m[1][0] * x + m[1][1] * y + m[1][2] * z;
    let b = m[2][0] * x + m[2][1] * y + m[2][2] * z;
    rgb(delinearized(r), delinearized(g), delinearized(b))
}

const E: f64 = 216.0 / 24389.0;
const K: f64 = 24389.0 / 27.0;

fn lab_f(t: f64) -> f64 {
    if t > E {
        t.cbrt()
    } else {
        (K * t + 16.0) / 116.0
    }
}

fn lab_invf(ft: f64) -> f64 {
    let ft3 = ft * ft * ft;
    if ft3 > E {
        ft3
    } else {
        (116.0 * ft - 16.0) / K
    }
}

/// CIE Y (0..100) of an L* (0..100).
pub fn y_from_lstar(l: f64) -> f64 {
    100.0 * lab_invf((l + 16.0) / 116.0)
}

/// CIE L* of a Y.
pub fn lstar_from_y(y: f64) -> f64 {
    lab_f(y / 100.0) * 116.0 - 16.0
}

/// The tone (L*) of a colour.
pub fn lstar(c: u32) -> f64 {
    lstar_from_y(xyz(c)[1])
}

/// The grey of a given L*.
pub fn grey(l: f64) -> u32 {
    let c = delinearized(y_from_lstar(l));
    rgb(c, c, c)
}

fn sanitize(deg: f64) -> f64 {
    let d = deg % 360.0;
    if d < 0.0 {
        d + 360.0
    } else {
        d
    }
}

fn signum(x: f64) -> f64 {
    if x < 0.0 {
        -1.0
    } else if x > 0.0 {
        1.0
    } else {
        0.0
    }
}

// ------------------------------------------------------------------ CAM16

/// CAM16's viewing conditions; only the default ones (sRGB D65, average surround, a
/// mid-grey background at 200/pi lux) are ever used.
struct Viewing {
    n: f64,
    aw: f64,
    nbb: f64,
    ncb: f64,
    c: f64,
    nc: f64,
    rgb_d: [f64; 3],
    fl: f64,
    fl_root: f64,
    z: f64,
}

fn viewing() -> &'static Viewing {
    static V: std::sync::OnceLock<Viewing> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        let adapting = (200.0 / PI) * y_from_lstar(50.0) / 100.0;
        let background_lstar = 50.0f64;
        let surround = 2.0f64;
        let [x, y, z] = WHITE_D65;
        let r_w = x * 0.401288 + y * 0.650173 + z * -0.051461;
        let g_w = x * -0.250268 + y * 1.204414 + z * 0.045854;
        let b_w = x * -0.002079 + y * 0.048952 + z * 0.953127;
        let f = 0.8 + surround / 10.0;
        let c = if f >= 0.9 {
            0.59 + (0.69 - 0.59) * ((f - 0.9) * 10.0)
        } else {
            0.525 + (0.59 - 0.525) * ((f - 0.8) * 10.0)
        };
        let d = (f * (1.0 - (1.0 / 3.6) * ((-adapting - 42.0) / 92.0).exp())).clamp(0.0, 1.0);
        let nc = f;
        let rgb_d = [d * (100.0 / r_w) + 1.0 - d, d * (100.0 / g_w) + 1.0 - d, d * (100.0 / b_w) + 1.0 - d];
        let k = 1.0 / (5.0 * adapting + 1.0);
        let k4 = k * k * k * k;
        let k4f = 1.0 - k4;
        let fl = k4 * adapting + 0.1 * k4f * k4f * (5.0 * adapting).cbrt();
        let n = y_from_lstar(background_lstar) / WHITE_D65[1];
        let z = 1.48 + n.sqrt();
        let nbb = 0.725 / n.powf(0.2);
        let factors = [
            (fl * rgb_d[0] * r_w / 100.0).powf(0.42),
            (fl * rgb_d[1] * g_w / 100.0).powf(0.42),
            (fl * rgb_d[2] * b_w / 100.0).powf(0.42),
        ];
        let a = factors.map(|f| 400.0 * f / (f + 27.13));
        let aw = (2.0 * a[0] + a[1] + 0.05 * a[2]) * nbb;
        Viewing { n, aw, nbb, ncb: nbb, c, nc, rgb_d, fl, fl_root: fl.powf(0.25), z }
    })
}

/// A colour in CAM16: lightness J, chroma, hue, and the UCS coordinates distance needs.
#[derive(Clone, Copy, Debug)]
pub struct Cam {
    pub hue: f64,
    pub chroma: f64,
    pub j: f64,
    jstar: f64,
    astar: f64,
    bstar: f64,
}

impl Cam {
    pub fn of(c: u32) -> Cam {
        let v = viewing();
        let [x, y, z] = xyz(c);
        let r_c = 0.401288 * x + 0.650173 * y - 0.051461 * z;
        let g_c = -0.250268 * x + 1.204414 * y + 0.045854 * z;
        let b_c = -0.002079 * x + 0.048952 * y + 0.953127 * z;
        let adapt = |d: f64| {
            let af = (v.fl * d.abs() / 100.0).powf(0.42);
            signum(d) * 400.0 * af / (af + 27.13)
        };
        let ra = adapt(v.rgb_d[0] * r_c);
        let ga = adapt(v.rgb_d[1] * g_c);
        let ba = adapt(v.rgb_d[2] * b_c);
        let a = (11.0 * ra + -12.0 * ga + ba) / 11.0;
        let b = (ra + ga - 2.0 * ba) / 9.0;
        let u = (20.0 * ra + 20.0 * ga + 21.0 * ba) / 20.0;
        let p2 = (40.0 * ra + 20.0 * ga + ba) / 20.0;
        let hue = sanitize(b.atan2(a).to_degrees());
        let ac = p2 * v.nbb;
        let j = 100.0 * (ac / v.aw).powf(v.c * v.z);
        let hue_prime = if hue < 20.14 { hue + 360.0 } else { hue };
        let e_hue = 0.25 * ((hue_prime.to_radians() + 2.0).cos() + 3.8);
        let p1 = 50000.0 / 13.0 * e_hue * v.nc * v.ncb;
        let t = p1 * a.hypot(b) / (u + 0.305);
        let alpha = t.powf(0.9) * (1.64 - 0.29f64.powf(v.n)).powf(0.73);
        let chroma = alpha * (j / 100.0).sqrt();
        Cam::from_jch(j, chroma, hue)
    }

    pub fn from_jch(j: f64, chroma: f64, hue: f64) -> Cam {
        let v = viewing();
        let m = chroma * v.fl_root;
        let hr = hue.to_radians();
        let jstar = (1.0 + 100.0 * 0.007) * j / (1.0 + 0.007 * j);
        let mstar = 1.0 / 0.0228 * (0.0228 * m).ln_1p();
        Cam { hue, chroma, j, jstar, astar: mstar * hr.cos(), bstar: mstar * hr.sin() }
    }

    pub fn distance(&self, o: &Cam) -> f64 {
        let dj = self.jstar - o.jstar;
        let da = self.astar - o.astar;
        let db = self.bstar - o.bstar;
        1.41 * (dj * dj + da * da + db * db).sqrt().powf(0.63)
    }

    /// Back to sRGB, clamped into the gamut.
    pub fn colour(&self) -> u32 {
        let v = viewing();
        let alpha = if self.chroma == 0.0 || self.j == 0.0 { 0.0 } else { self.chroma / (self.j / 100.0).sqrt() };
        let t = (alpha / (1.64 - 0.29f64.powf(v.n)).powf(0.73)).powf(1.0 / 0.9);
        let hr = self.hue.to_radians();
        let e_hue = 0.25 * ((hr + 2.0).cos() + 3.8);
        let ac = v.aw * (self.j / 100.0).powf(1.0 / v.c / v.z);
        let p1 = e_hue * (50000.0 / 13.0) * v.nc * v.ncb;
        let p2 = ac / v.nbb;
        let (hs, hc) = hr.sin_cos();
        let gamma = 23.0 * (p2 + 0.305) * t / (23.0 * p1 + 11.0 * t * hc + 108.0 * t * hs);
        let a = gamma * hc;
        let b = gamma * hs;
        let ra = (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0;
        let ga = (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0;
        let ba = (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0;
        let unadapt = |x: f64| {
            let base = (27.13 * x.abs() / (400.0 - x.abs())).max(0.0);
            signum(x) * (100.0 / v.fl) * base.powf(1.0 / 0.42)
        };
        let rf = unadapt(ra) / v.rgb_d[0];
        let gf = unadapt(ga) / v.rgb_d[1];
        let bf = unadapt(ba) / v.rgb_d[2];
        let x = 1.86206786 * rf - 1.01125463 * gf + 0.14918677 * bf;
        let y = 0.38752654 * rf + 0.62144744 * gf - 0.00897398 * bf;
        let z = -0.01584150 * rf - 0.03412294 * gf + 1.04996444 * bf;
        from_xyz(x, y, z)
    }
}

// ------------------------------------------------------------------ HCT

/// Hue, chroma, tone: the colour space Material 3 thinks in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hct {
    pub hue: f64,
    pub chroma: f64,
    pub tone: f64,
}

impl Hct {
    pub fn of(c: u32) -> Hct {
        let cam = Cam::of(c);
        Hct { hue: cam.hue, chroma: cam.chroma, tone: lstar(c) }
    }

    /// The sRGB colour nearest to this hue, chroma and tone: the tone is kept exactly,
    /// the chroma is the most the gamut allows up to the one asked for.
    pub fn solve(hue: f64, chroma: f64, tone: f64) -> u32 {
        if chroma < 1.0 || tone.round() <= 0.0 || tone.round() >= 100.0 {
            return grey(tone);
        }
        let hue = sanitize(hue);
        let (mut low, mut high, mut mid) = (0.0f64, chroma, chroma);
        let mut first = true;
        let mut answer: Option<Cam> = None;
        while (low - high).abs() >= 0.4 {
            let found = find_by_j(hue, mid, tone);
            if first {
                if let Some(cam) = found {
                    return cam.colour();
                }
                first = false;
                mid = low + (high - low) / 2.0;
                continue;
            }
            match found {
                None => high = mid,
                Some(cam) => {
                    answer = Some(cam);
                    low = mid;
                }
            }
            mid = low + (high - low) / 2.0;
        }
        answer.map(|c| c.colour()).unwrap_or_else(|| grey(tone))
    }
}

fn find_by_j(hue: f64, chroma: f64, tone: f64) -> Option<Cam> {
    let (mut low, mut high) = (0.0f64, 100.0f64);
    let (mut best_dl, mut best_de) = (1000.0f64, 1000.0f64);
    let mut best: Option<Cam> = None;
    while (low - high).abs() > 0.01 {
        let mid = low + (high - low) / 2.0;
        let clipped = Cam::from_jch(mid, chroma, hue).colour();
        let clipped_l = lstar(clipped);
        let dl = (tone - clipped_l).abs();
        if dl < 0.2 {
            let cam = Cam::of(clipped);
            let de = cam.distance(&Cam::from_jch(cam.j, cam.chroma, hue));
            if de <= 1.0 && de <= best_de {
                best_dl = dl;
                best_de = de;
                best = Some(cam);
            }
        }
        if best_dl == 0.0 && best_de == 0.0 {
            break;
        }
        if clipped_l < tone {
            low = mid;
        } else {
            high = mid;
        }
    }
    best
}

// ------------------------------------------------------------------ palettes and schemes

/// One hue at one chroma, at every tone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tonal {
    pub hue: f64,
    pub chroma: f64,
}

impl Tonal {
    pub fn new(hue: f64, chroma: f64) -> Tonal {
        Tonal { hue: sanitize(hue), chroma }
    }
    pub fn tone(&self, t: f64) -> u32 {
        Hct::solve(self.hue, self.chroma, t)
    }
}

/// The scheme variants of caelestia's `>variant` list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    TonalSpot,
    Vibrant,
    Expressive,
    Fidelity,
    Content,
    FruitSalad,
    Rainbow,
    Neutral,
    Monochrome,
}

pub const VARIANTS: [Variant; 9] = [
    Variant::TonalSpot,
    Variant::Vibrant,
    Variant::Expressive,
    Variant::Fidelity,
    Variant::Content,
    Variant::FruitSalad,
    Variant::Rainbow,
    Variant::Neutral,
    Variant::Monochrome,
];

pub const VARIANT_WORDS: [&str; 9] =
    ["tonalspot", "vibrant", "expressive", "fidelity", "content", "fruitsalad", "rainbow", "neutral", "monochrome"];

impl Variant {
    pub fn word(self) -> &'static str {
        VARIANT_WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<Variant> {
        let s = s.trim().to_ascii_lowercase().replace(['-', '_', ' '], "");
        VARIANT_WORDS.iter().position(|w| *w == s).map(|i| VARIANTS[i])
    }
    /// What the launcher's `>variant` list says under the name.
    pub fn description(self) -> &'static str {
        match self {
            Variant::TonalSpot => "Pastel palette with a low chroma",
            Variant::Vibrant => "Maximum colourfulness for the primary palette",
            Variant::Expressive => "Playful theme with the source hue rotated",
            Variant::Fidelity => "Palette true to the source colour",
            Variant::Content => "Palette built around the source colour",
            Variant::FruitSalad => "A playful theme of rotated hues",
            Variant::Rainbow => "A playful theme with neutral surfaces",
            Variant::Neutral => "Close to grayscale, a hint of chroma",
            Variant::Monochrome => "All the colours are grayscale",
        }
    }
}

fn rotated(source: f64, hues: &[f64], rotations: &[f64]) -> f64 {
    for i in 0..hues.len() - 1 {
        if hues[i] < source && source < hues[i + 1] {
            return sanitize(source + rotations[i]);
        }
    }
    source
}

/// The six palettes a variant derives from one source colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palettes {
    pub primary: Tonal,
    pub secondary: Tonal,
    pub tertiary: Tonal,
    pub neutral: Tonal,
    pub neutral_variant: Tonal,
    pub error: Tonal,
}

pub fn palettes(source: u32, variant: Variant) -> Palettes {
    let s = Hct::of(source);
    let h = s.hue;
    let error = Tonal::new(25.0, 84.0);
    let p = |hue: f64, chroma: f64| Tonal::new(hue, chroma);
    let (primary, secondary, tertiary, neutral, neutral_variant) = match variant {
        Variant::TonalSpot => (p(h, 36.0), p(h, 16.0), p(h + 60.0, 24.0), p(h, 6.0), p(h, 8.0)),
        Variant::Vibrant => {
            let hues = [0.0, 41.0, 61.0, 101.0, 131.0, 181.0, 251.0, 301.0, 360.0];
            let sec = [18.0, 15.0, 10.0, 12.0, 15.0, 18.0, 15.0, 12.0, 12.0];
            let ter = [35.0, 30.0, 20.0, 25.0, 30.0, 35.0, 30.0, 25.0, 25.0];
            (p(h, 200.0), p(rotated(h, &hues, &sec), 24.0), p(rotated(h, &hues, &ter), 32.0), p(h, 10.0), p(h, 12.0))
        }
        Variant::Expressive => {
            let hues = [0.0, 21.0, 51.0, 121.0, 151.0, 191.0, 271.0, 321.0, 360.0];
            let sec = [45.0, 95.0, 45.0, 20.0, 45.0, 90.0, 45.0, 45.0, 45.0];
            let ter = [120.0, 120.0, 20.0, 45.0, 20.0, 15.0, 20.0, 120.0, 120.0];
            (
                p(h + 240.0, 40.0),
                p(rotated(h, &hues, &sec), 24.0),
                p(rotated(h, &hues, &ter), 32.0),
                p(h + 15.0, 8.0),
                p(h + 15.0, 12.0),
            )
        }
        Variant::Fidelity | Variant::Content => {
            let c = s.chroma;
            (p(h, c), p(h, (c - 32.0).max(c * 0.5)), p(h + 60.0, (c * 0.6).max(24.0)), p(h, c / 8.0), p(h, c / 8.0 + 4.0))
        }
        Variant::FruitSalad => (p(h - 50.0, 48.0), p(h - 50.0, 36.0), p(h, 36.0), p(h, 10.0), p(h, 16.0)),
        Variant::Rainbow => (p(h, 48.0), p(h, 16.0), p(h + 60.0, 24.0), p(h, 0.0), p(h, 0.0)),
        Variant::Neutral => (p(h, 12.0), p(h, 8.0), p(h, 16.0), p(h, 2.0), p(h, 2.0)),
        Variant::Monochrome => (p(h, 0.0), p(h, 0.0), p(h, 0.0), p(h, 0.0), p(h, 0.0)),
    };
    Palettes { primary, secondary, tertiary, neutral, neutral_variant, error }
}

/// Every Material 3 colour role the frame shell paints with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scheme {
    pub dark: bool,
    pub primary: u32,
    pub on_primary: u32,
    pub primary_container: u32,
    pub on_primary_container: u32,
    pub secondary: u32,
    pub on_secondary: u32,
    pub secondary_container: u32,
    pub on_secondary_container: u32,
    pub tertiary: u32,
    pub on_tertiary: u32,
    pub tertiary_container: u32,
    pub on_tertiary_container: u32,
    pub error: u32,
    pub on_error: u32,
    pub error_container: u32,
    pub on_error_container: u32,
    pub surface: u32,
    pub surface_dim: u32,
    pub surface_bright: u32,
    pub surface_container_lowest: u32,
    pub surface_container_low: u32,
    pub surface_container: u32,
    pub surface_container_high: u32,
    pub surface_container_highest: u32,
    pub on_surface: u32,
    pub on_surface_variant: u32,
    pub outline: u32,
    pub outline_variant: u32,
    pub inverse_surface: u32,
    pub inverse_on_surface: u32,
    pub inverse_primary: u32,
    pub shadow: u32,
    pub scrim: u32,
    pub success: u32,
    pub success_container: u32,
}

/// The scheme of one source colour, one variant, light or dark.
pub fn scheme(source: u32, variant: Variant, dark: bool) -> Scheme {
    let pal = palettes(source, variant);
    let pick = |light: f64, dk: f64| if dark { dk } else { light };
    let mono = variant == Variant::Monochrome;
    let (p, s, t, n, nv, e) = (pal.primary, pal.secondary, pal.tertiary, pal.neutral, pal.neutral_variant, pal.error);
    let (pt, opt, pct, opct) = if mono { (pick(0.0, 100.0), pick(90.0, 10.0), pick(25.0, 85.0), pick(100.0, 0.0)) } else { (pick(40.0, 80.0), pick(100.0, 20.0), pick(90.0, 30.0), pick(10.0, 90.0)) };
    let roles = |pal: Tonal| (pal.tone(pick(40.0, 80.0)), pal.tone(pick(100.0, 20.0)), pal.tone(pick(90.0, 30.0)), pal.tone(pick(10.0, 90.0)));
    let (secondary, on_secondary, secondary_container, on_secondary_container) = roles(s);
    let (tertiary, on_tertiary, tertiary_container, on_tertiary_container) = roles(t);
    let (error, on_error, error_container, on_error_container) = roles(e);
    // `success` is caelestia's own role: a fixed green, not a palette of the source.
    let green = Tonal::new(145.0, 24.0);
    Scheme {
        dark,
        primary: p.tone(pt),
        on_primary: p.tone(opt),
        primary_container: p.tone(pct),
        on_primary_container: p.tone(opct),
        secondary,
        on_secondary,
        secondary_container,
        on_secondary_container,
        tertiary,
        on_tertiary,
        tertiary_container,
        on_tertiary_container,
        error,
        on_error,
        error_container,
        on_error_container,
        surface: n.tone(pick(98.0, 6.0)),
        surface_dim: n.tone(pick(87.0, 6.0)),
        surface_bright: n.tone(pick(98.0, 24.0)),
        surface_container_lowest: n.tone(pick(100.0, 4.0)),
        surface_container_low: n.tone(pick(96.0, 10.0)),
        surface_container: n.tone(pick(94.0, 12.0)),
        surface_container_high: n.tone(pick(92.0, 17.0)),
        surface_container_highest: n.tone(pick(90.0, 22.0)),
        on_surface: n.tone(pick(10.0, 90.0)),
        on_surface_variant: nv.tone(pick(30.0, 80.0)),
        outline: nv.tone(pick(50.0, 60.0)),
        outline_variant: nv.tone(pick(80.0, 30.0)),
        inverse_surface: n.tone(pick(20.0, 90.0)),
        inverse_on_surface: n.tone(pick(95.0, 20.0)),
        inverse_primary: p.tone(pick(80.0, 40.0)),
        shadow: 0,
        scrim: 0,
        success: green.tone(pick(40.0, 80.0)),
        success_container: green.tone(pick(90.0, 30.0)),
    }
}

// ------------------------------------------------------------------ the source colour

/// The colour a scheme grows from, picked out of a picture the way Material's `Score`
/// does: colours are counted, each hue is credited with its neighbours' share
/// ("excited" proportion), and the most populous colourful one wins. A picture with
/// nothing colourful in it gives `fallback`.
pub fn source_colour(pixels: &[u32], fallback: u32) -> u32 {
    if pixels.is_empty() {
        return fallback;
    }
    // Quantise to 4 bits a channel and average what falls into each box.
    let mut sums = vec![[0u64; 4]; 4096];
    for &px in pixels {
        let i = ((red(px) >> 4) << 8 | (green(px) >> 4) << 4 | blue(px) >> 4) as usize;
        let s = &mut sums[i];
        s[0] += red(px) as u64;
        s[1] += green(px) as u64;
        s[2] += blue(px) as u64;
        s[3] += 1;
    }
    let colours: Vec<(Hct, u32, f64)> = sums
        .iter()
        .filter(|s| s[3] > 0)
        .map(|s| {
            let c = rgb((s[0] / s[3]) as u32, (s[1] / s[3]) as u32, (s[2] / s[3]) as u32);
            (Hct::of(c), c, s[3] as f64)
        })
        .collect();
    let total: f64 = colours.iter().map(|c| c.2).sum();
    let mut hue_pop = [0.0f64; 360];
    for (hct, _, pop) in &colours {
        hue_pop[(hct.hue.floor() as usize).min(359)] += pop;
    }
    let mut excited = [0.0f64; 360];
    for hue in 0..360i32 {
        let proportion = hue_pop[hue as usize] / total;
        for i in hue - 14..hue + 16 {
            excited[i.rem_euclid(360) as usize] += proportion;
        }
    }
    let mut scored: Vec<(f64, Hct, u32)> = colours
        .iter()
        .filter_map(|(hct, c, _)| {
            let proportion = excited[(sanitize(hct.hue.round()) as usize).min(359)];
            if hct.chroma < 5.0 || proportion <= 0.01 {
                return None;
            }
            let chroma_weight = if hct.chroma < 48.0 { 0.1 } else { 0.3 };
            Some((proportion * 100.0 * 0.7 + (hct.chroma - 48.0) * chroma_weight, *hct, *c))
        })
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored.first().map(|s| s.2).unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primaries_have_their_known_hct() {
        let h = Hct::of(0x0000FF);
        assert!((h.hue - 282.788).abs() < 0.01, "{h:?}");
        assert!((h.chroma - 87.230).abs() < 0.01, "{h:?}");
        assert!((h.tone - 32.302).abs() < 0.01, "{h:?}");
        let r = Hct::of(0xFF0000);
        assert!((r.hue - 27.408).abs() < 0.01 && (r.chroma - 113.357).abs() < 0.01, "{r:?}");
    }

    #[test]
    fn solving_a_colours_own_hct_gives_the_colour_back() {
        for c in [0x4285F4, 0xB33B15, 0x6750A4, 0x00FF00, 0x808080] {
            let h = Hct::of(c);
            let back = Hct::solve(h.hue, h.chroma, h.tone);
            let d = |a: u32, b: u32| (a as i32 - b as i32).abs();
            assert!(
                d(red(c), red(back)) <= 2 && d(green(c), green(back)) <= 2 && d(blue(c), blue(back)) <= 2,
                "{c:06X} -> {back:06X}"
            );
        }
    }

    /// The light scheme of the video's ink wallpaper: its active workspace pill and
    /// calendar "today" are `#8A4B3E`, the frame `#FDF6F3`, the cards `#F8E8E3`.
    #[test]
    fn a_tonal_spot_of_the_videos_accent_lands_on_its_colours() {
        let s = scheme(0x8A4B3E, Variant::TonalSpot, false);
        let near = |a: u32, b: u32, tol: i32| {
            let d = |x: u32, y: u32| ((x as i32) - (y as i32)).abs();
            d(red(a), red(b)) <= tol && d(green(a), green(b)) <= tol && d(blue(a), blue(b)) <= tol
        };
        eprintln!(
            "primary {:06X} surface {:06X} container {:06X} on_surface {:06X}",
            s.primary, s.surface, s.surface_container, s.on_surface
        );
        assert!(near(s.surface, 0xFDF6F3, 6), "{:06X}", s.surface);
        assert!(near(s.surface_container, 0xF8E8E3, 8), "{:06X}", s.surface_container);
        assert!(near(s.primary, 0x8A4B3E, 14), "{:06X}", s.primary);
    }
}
