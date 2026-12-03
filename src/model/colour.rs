//! **A text that is exactly a colour value**: the CSS
//! formats, read into the sRGB swatch a Colors card draws. Out-of-sRGB formats are converted
//! for the swatch only and clamped to the gamut; `cmyk()` converts naively (no profile).

/// sRGB and alpha, each 0..=255.
pub type Rgba = [u8; 4];

/// The swatch of `text` when the whole trimmed text is one colour value; else `None`.
pub fn parse(text: &str) -> Option<Rgba> {
    let t = text.trim().to_ascii_lowercase();
    if let Some(hex) = t.strip_prefix('#') {
        return hex_colour(hex);
    }
    let (name, rest) = t.split_once('(')?;
    let args = rest.strip_suffix(')')?;
    if args.contains(['(', ')']) {
        return None;
    }
    let toks: Vec<&str> = args.split(|c: char| c.is_whitespace() || c == ',' || c == '/').filter(|s| !s.is_empty()).collect();
    let body = if name == "cmyk" { 4 } else { 3 };
    if toks.len() != body && toks.len() != body + 1 {
        return None;
    }
    let alpha = match toks.get(body) {
        Some(a) => (num(a, 1.0)?.clamp(0.0, 1.0) * 255.0).round() as u8,
        None => 255,
    };
    let c = &toks[..body];
    // Every arm yields gamma-encoded sRGB in 0..1 (unclamped); NaN marks a bad component.
    let enc: [f64; 3] = match name {
        "rgb" | "rgba" => {
            let ch = |i: usize| num(c[i], 255.0).map(|v| v / 255.0);
            [ch(0)?, ch(1)?, ch(2)?]
        }
        "hsl" | "hsla" => hsl_to_rgb(hue(c[0])?, pct(c[1])?, pct(c[2])?),
        "hwb" => {
            let (w, b) = (pct(c[1])?.clamp(0.0, 1.0), pct(c[2])?.clamp(0.0, 1.0));
            let (w, b) = if w + b >= 1.0 { (w / (w + b), b / (w + b)) } else { (w, b) };
            hsl_to_rgb(hue(c[0])?, 1.0, 0.5).map(|v| v * (1.0 - w - b) + w)
        }
        "cmyk" => {
            let k = frac(c[3])?;
            [frac(c[0])?, frac(c[1])?, frac(c[2])?].map(|v| (1.0 - v) * (1.0 - k))
        }
        "lab" => lab_to_rgb(num(c[0], 100.0)?.clamp(0.0, 100.0), num(c[1], 125.0)?, num(c[2], 125.0)?),
        "lch" => {
            let (ch, h) = (num(c[1], 150.0)?.max(0.0), hue(c[2])?.to_radians());
            lab_to_rgb(num(c[0], 100.0)?.clamp(0.0, 100.0), ch * h.cos(), ch * h.sin())
        }
        "oklab" => oklab_to_rgb(num(c[0], 1.0)?.clamp(0.0, 1.0), num(c[1], 0.4)?, num(c[2], 0.4)?),
        "oklch" => {
            let (ch, h) = (num(c[1], 0.4)?.max(0.0), hue(c[2])?.to_radians());
            oklab_to_rgb(num(c[0], 1.0)?.clamp(0.0, 1.0), ch * h.cos(), ch * h.sin())
        }
        _ => return None,
    };
    let u = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some([u(enc[0]), u(enc[1]), u(enc[2]), alpha])
}

fn hex_colour(h: &str) -> Option<Rgba> {
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let d: Vec<u8> = h.chars().map(|c| c.to_digit(16).unwrap() as u8).collect();
    match d.len() {
        3 | 4 => {
            let v = |i: usize| d.get(i).map_or(255, |x| x * 17);
            Some([v(0), v(1), v(2), v(3)])
        }
        6 | 8 => {
            let v = |i: usize| d.get(i * 2).map_or(255, |x| x * 16 + d[i * 2 + 1]);
            Some([v(0), v(1), v(2), v(3)])
        }
        _ => None,
    }
}

/// A number, or a percentage of `full`; `none` is 0.
fn num(s: &str, full: f64) -> Option<f64> {
    if s == "none" {
        return Some(0.0);
    }
    match s.strip_suffix('%') {
        Some(p) => float(p).map(|v| v / 100.0 * full),
        None => float(s),
    }
}

fn float(s: &str) -> Option<f64> {
    // Rust's parser accepts "inf", "nan", "infinity": a colour has none of those.
    if !s.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | 'e')) {
        return None;
    }
    s.parse().ok()
}

/// A saturation/lightness/whiteness: `40%` or `0.4`... CSS `hsl()` takes a bare number as a
/// percentage too, so both are read as a 0..100 count.
fn pct(s: &str) -> Option<f64> {
    float(s.strip_suffix('%').unwrap_or(s)).map(|v| v / 100.0)
}

/// 0..1 from a percentage or a fraction (cmyk).
fn frac(s: &str) -> Option<f64> {
    match s.strip_suffix('%') {
        Some(p) => float(p).map(|v| v / 100.0),
        None => float(s),
    }
    .map(|v| v.clamp(0.0, 1.0))
}

/// Degrees from a bare number, `deg`, `grad`, `rad` or `turn`; normalised to 0..360.
fn hue(s: &str) -> Option<f64> {
    let (v, k) = if let Some(v) = s.strip_suffix("deg") {
        (v, 1.0)
    } else if let Some(v) = s.strip_suffix("grad") {
        (v, 0.9)
    } else if let Some(v) = s.strip_suffix("rad") {
        (v, 180.0 / std::f64::consts::PI)
    } else if let Some(v) = s.strip_suffix("turn") {
        (v, 360.0)
    } else if s == "none" {
        ("0", 1.0)
    } else {
        (s, 1.0)
    };
    float(v).map(|v| (v * k).rem_euclid(360.0))
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [f64; 3] {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let a = s * l.min(1.0 - l);
    let f = |n: f64| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}

/// Gamma-encodes linear light, clamping to the sRGB gamut first.
fn encode(lin: [f64; 3]) -> [f64; 3] {
    lin.map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
    })
}

/// CIE Lab (D50) to sRGB.
fn lab_to_rgb(l: f64, a: f64, b: f64) -> [f64; 3] {
    const EPS: f64 = 216.0 / 24389.0;
    const KAPPA: f64 = 24389.0 / 27.0;
    let fy = (l + 16.0) / 116.0;
    let (fx, fz) = (fy + a / 500.0, fy - b / 200.0);
    let cube = |f: f64| if f * f * f > EPS { f * f * f } else { (116.0 * f - 16.0) / KAPPA };
    let y = if l > KAPPA * EPS { fy * fy * fy } else { l / KAPPA };
    let (x, z) = (cube(fx) * 0.96422, cube(fz) * 0.82521);
    encode([
        3.1338561 * x - 1.6168667 * y - 0.4906146 * z,
        -0.9787684 * x + 1.9161415 * y + 0.0334540 * z,
        0.0719453 * x - 0.2289914 * y + 1.4052427 * z,
    ])
}

/// Oklab to sRGB.
fn oklab_to_rgb(l: f64, a: f64, b: f64) -> [f64; 3] {
    let lc = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let mc = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let sc = (l - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    encode([
        4.0767416621 * lc - 3.3077115913 * mc + 0.2309699292 * sc,
        -1.2684380046 * lc + 2.6097574011 * mc - 0.3413193965 * sc,
        -0.0041960863 * lc - 0.7034186147 * mc + 1.7076147010 * sc,
    ])
}
