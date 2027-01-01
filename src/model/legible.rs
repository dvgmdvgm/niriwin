//! **A program's picture on a ground its author did not think of**: a white glyph made for a dark taskbar
//! is not there on paper. [`fit`] says whether a picture can be made out where it is to stand, and if not
//! draws it again: one of a single tone in the ink, one of many colours with an edge of ink round it. Pure.

use crate::model::settings::contrast_ratio;

/// Below this contrast to the ground a pixel is not seen (WCAG asks 3 of a graphic; a glyph a little under
/// that is still found, and one redrawn for nothing is its program's colours lost).
const SEEN: f64 = 2.2;
/// The share of the picture's rim that has to be lost before anything is done about it.
const LOST: f32 = 0.55;
/// The share of a picture that is grey for it to be one glyph and no logo.
const GLYPH: f32 = 0.6;

/// `px` (BGRA, `w` by `h`; `premul`: colours times alpha) drawn again so that it reads on `ground` in `ink`;
/// `None`: it reads as it is.
pub fn fit(px: &[u8], w: usize, h: usize, premul: bool, ground: u32, ink: u32) -> Option<Vec<u8>> {
    if w == 0 || h == 0 || px.len() < w * h * 4 {
        return None;
    }
    let alpha = |x: i32, y: i32| if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 { 0 } else { px[(y as usize * w + x as usize) * 4 + 3] };
    let colour = |i: usize| {
        let p = &px[i * 4..i * 4 + 4];
        let a = p[3].max(1) as u32;
        let c = |v: u8| if premul { (v as u32 * 255 / a).min(255) } else { v as u32 };
        c(p[2]) << 16 | c(p[1]) << 8 | c(p[0])
    };
    // How deep into the picture its rim goes: a pixel on the screen, whatever size it was drawn at.
    let deep = (w as i32 / 20).max(1);
    let rim = |i: usize| {
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        [(deep, 0), (-deep, 0), (0, deep), (0, -deep)].iter().any(|(dx, dy)| alpha(x + dx, y + dy) < 64)
    };
    let (mut edge, mut lost, mut all, mut grey) = (0.0, 0.0, 0.0f32, 0.0);
    let (mut lo, mut hi) = (1.0f32, 0.0f32);
    for i in (0..w * h).filter(|i| px[i * 4 + 3] >= 96) {
        let c = colour(i);
        let n = neutral(c);
        all += 1.0;
        grey += n;
        if n > 0.5 {
            (lo, hi) = (lo.min(tone(c)), hi.max(tone(c)));
        }
        if rim(i) {
            edge += 1.0;
            lost += (contrast_ratio(c, ground) < SEEN) as u8 as f32;
        }
    }
    if edge == 0.0 || lost / edge < LOST {
        return None;
    }
    let glyph = grey / all >= GLYPH;
    let light = tone(ground) > 0.5;
    let mut out = px[..w * h * 4].to_vec();
    for i in (0..w * h).filter(|i| px[i * 4 + 3] > 0) {
        let c = colour(i);
        let to = if glyph {
            // The tones change places: what stood out against the other ground is the ink now, what lay in it the
            // ground. A mark in colour on it (a badge, a dot) keeps its own.
            let t = if light { tone(c) / hi.max(0.01) } else { (1.0 - tone(c)) / (1.0 - lo).max(0.01) };
            mix(c, mix(ground, ink, t.clamp(0.0, 1.0)), neutral(c))
        } else if rim(i) {
            mix(c, ink, 0.8)
        } else {
            continue;
        };
        let a = px[i * 4 + 3] as u32;
        for (k, shift) in [0, 8, 16].into_iter().enumerate() {
            let v = to >> shift & 0xFF;
            out[i * 4 + k] = if premul { (v * a + 127) / 255 } else { v } as u8;
        }
    }
    Some(out)
}

/// 1 for a grey, 0 for a colour.
fn neutral(c: u32) -> f32 {
    let v = [c >> 16 & 0xFF, c >> 8 & 0xFF, c & 0xFF];
    let spread = (v.iter().max().unwrap() - v.iter().min().unwrap()) as f32 / 255.0;
    1.0 - ((spread - 0.12) / 0.16).clamp(0.0, 1.0)
}

/// How light it looks, 0 to 1.
fn tone(c: u32) -> f32 {
    (0.299 * (c >> 16 & 0xFF) as f32 + 0.587 * (c >> 8 & 0xFF) as f32 + 0.114 * (c & 0xFF) as f32) / 255.0
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |c, s| {
        let (x, y) = ((a >> s & 0xFF) as f32, (b >> s & 0xFF) as f32);
        c | ((x + (y - x) * t).round() as u32) << s
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAPER: u32 = 0xF6_E8_DD;
    const NIGHT: u32 = 0x1B_22_30;
    const INK: u32 = 0x1B_13_0D;
    const PALE: u32 = 0xE9_ED_F7;

    /// 16 by 16, clear at the sides; `at` says the colour of each pixel of the square within.
    fn picture(at: impl Fn(usize, usize) -> u32) -> Vec<u8> {
        (0..256).flat_map(|i| {
            let (x, y) = (i % 16, i / 16);
            if !(3..13).contains(&x) || !(3..13).contains(&y) {
                return [0, 0, 0, 0];
            }
            let c = at(x, y);
            [c as u8, (c >> 8) as u8, (c >> 16) as u8, 255]
        }).collect()
    }

    fn pixel(p: &[u8], x: usize, y: usize) -> u32 {
        let i = (y * 16 + x) * 4;
        (p[i + 2] as u32) << 16 | (p[i + 1] as u32) << 8 | p[i] as u32
    }

    #[test]
    fn a_white_glyph_is_ink_on_paper_and_itself_on_a_dark_ground() {
        let p = picture(|_, _| 0xFF_FF_FF);
        let on = fit(&p, 16, 16, true, PAPER, INK).expect("white on paper is not seen");
        assert_eq!(pixel(&on, 8, 8), INK);
        assert_eq!(on[3], 0, "what was clear is clear");
        assert_eq!(fit(&p, 16, 16, true, NIGHT, PALE), None);
    }

    #[test]
    fn a_black_glyph_is_pale_by_night() {
        let p = picture(|_, _| 0x10_10_10);
        assert_eq!(pixel(&fit(&p, 16, 16, false, NIGHT, PALE).expect("black on night"), 8, 8), PALE);
        assert_eq!(fit(&p, 16, 16, false, PAPER, INK), None);
    }

    #[test]
    fn a_badge_in_colour_keeps_its_colour() {
        let p = picture(|x, y| if x > 9 && y > 9 { 0xE0_20_20 } else { 0xFF_FF_FF });
        let on = fit(&p, 16, 16, true, PAPER, INK).expect("still mostly lost");
        assert_eq!((pixel(&on, 5, 5), pixel(&on, 11, 11)), (INK, 0xE0_20_20));
    }

    #[test]
    fn white_on_a_coloured_plate_is_left_alone() {
        let p = picture(|x, y| if (6..10).contains(&x) && (6..10).contains(&y) { 0xFF_FF_FF } else { 0x20_60_D0 });
        assert_eq!(fit(&p, 16, 16, true, PAPER, INK), None);
    }

    #[test]
    fn a_logo_that_sinks_into_the_ground_gets_an_edge_and_keeps_its_middle() {
        let p = picture(|_, _| 0x18_20_58);
        let on = fit(&p, 16, 16, true, NIGHT, PALE).expect("navy on night");
        assert_eq!(pixel(&on, 8, 8), 0x18_20_58);
        assert!(contrast_ratio(pixel(&on, 3, 8), NIGHT) > 4.0);
    }

    #[test]
    fn half_clear_pixels_stay_half_clear_and_premultiplied() {
        let mut p = picture(|_, _| 0xFF_FF_FF);
        let i = (8 * 16 + 8) * 4;
        p[i..i + 4].copy_from_slice(&[128, 128, 128, 128]);
        let on = fit(&p, 16, 16, true, PAPER, INK).unwrap();
        assert_eq!(on[i + 3], 128);
        assert!(on[i] < 20 && on[i + 2] < 20, "ink at half its strength");
    }
}
