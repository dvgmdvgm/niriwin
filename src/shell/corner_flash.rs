//! **What a firing hot corner shows** (`hot-corner-effects`): any of six short effects,
//! drawn together on one click-through overlay over the monitor and gone in about a
//! second. The model says which and where (`PlacementIntent::CornerFlash`); this file is
//! only pixels, on the render thread, which owns the one device context.
//!
//! Each effect is drawn as if from the **top-left** corner; a mirror transform turns it to
//! whichever corner fired. Circles are drawn whole around the corner and the window's own
//! edge clips them to the quarter that shows.

use std::time::Instant;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Brush, ID2D1DeviceContext, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
    D2D1_COLOR_SPACE_SRGB, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SetLayeredWindowAttributes, SetWindowPos, HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, WS_EX_NOREDIRECTIONBITMAP,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::model::config::CornerEffects;
use crate::model::geom::Rect;
use crate::model::ids::MonitorId;
use crate::shell::gpu::{Gpu, Kind, Surface};
use crate::shell::paint::Kit;
use crate::shell::{monitors, motion, overlay};

/// Each effect's length in milliseconds, in `CornerEffects` bit order.
const LENGTH_MS: [f32; 6] = [1100.0, 900.0, 800.0, 700.0, 900.0, 900.0];

/// One flash in flight. Dropping it takes its window down.
pub struct Flash {
    hwnd: HWND,
    surface: Surface,
    dpi: u32,
    /// The monitor's size in DIP.
    size: (f32, f32),
    corner: usize,
    effects: CornerEffects,
    start: Instant,
    /// The sparks' scatter, fixed for the length of one flash.
    seed: u32,
}

impl Drop for Flash {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Open the overlay over `bounds` (device pixels) and start the clock. `None` when there is
/// nothing to show: no effect chosen, animations reduced, or no window to be had.
pub fn start(gpu: &Gpu, monitor: MonitorId, bounds: Rect, corner: usize, effects: CornerEffects) -> Option<Flash> {
    if effects.0 == 0 || motion::reduced() {
        return None;
    }
    let at = (bounds.x as i32, bounds.y as i32, bounds.w as i32, bounds.h as i32);
    let hwnd = overlay::open(
        w!("NiriWinCornerFlash"),
        w!("NiriWin corner flash"),
        Some(wnd_proc),
        overlay::Brush::None,
        overlay::EX_CLICK_THROUGH | WS_EX_NOREDIRECTIONBITMAP,
        at,
    )?;
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), overlay::CLICK_THROUGH_ALPHA, LWA_ALPHA);
    }
    let surface = match gpu.surface(Kind::Ring, hwnd, at.2, at.3) {
        Ok(s) => s,
        Err(_) => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return None;
        }
    };
    let dpi = monitors::dpi_of(monitor);
    let k = 96.0 / dpi as f32;
    Some(Flash {
        hwnd,
        surface,
        dpi,
        size: (at.2 as f32 * k, at.3 as f32 * k),
        corner,
        effects,
        start: Instant::now(),
        seed: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos()) | 1,
    })
}

/// One frame. `false` once every chosen effect has run out: drop the flash then.
pub fn draw(gpu: &Gpu, f: &Flash) -> bool {
    let ms = f.start.elapsed().as_secs_f32() * 1000.0;
    if (0..6).filter(|&i| f.effects.has(i)).all(|i| ms > LENGTH_MS[i]) {
        return false;
    }
    unsafe {
        // Above overview, which may have opened after us.
        let _ = SetWindowPos(f.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
    }
    let accent = overlay::accent();
    let ok = gpu.draw(&f.surface, f.dpi, |kit| paint(kit, f.size, f.corner, f.effects, ms, f.seed, accent));
    ok.is_ok()
}

/// **One frame of the chosen effects**, `ms` into the flash, on a surface `size` DIP big,
/// growing out of `corner`. Public for the offscreen shots (`examples/corner_flash_shots.rs`).
pub fn paint(kit: &Kit, size: (f32, f32), corner: usize, effects: CornerEffects, ms: f32, seed: u32, accent: u32) {
    let (w, h) = size;
    unsafe {
        let dc = kit.dc();
        let mut before = Matrix3x2::default();
        dc.GetTransform(&mut before);
        let mirror = Matrix3x2 {
            M11: if corner & 1 == 0 { 1.0 } else { -1.0 },
            M12: 0.0,
            M21: 0.0,
            M22: if corner & 2 == 0 { 1.0 } else { -1.0 },
            M31: if corner & 1 == 0 { 0.0 } else { w },
            M32: if corner & 2 == 0 { 0.0 } else { h },
        };
        dc.SetTransform(&(mirror * before));
        let p = Pen { dc, accent };
        for i in (0..6).filter(|&i| effects.has(i)) {
            let t = ms / LENGTH_MS[i];
            if (0.0..=1.0).contains(&t) {
                match i {
                    0 => p.ripple(t, w, h),
                    1 => p.glow(t),
                    2 => p.sweep(t, w, h),
                    3 => p.arc(t),
                    4 => p.sparks(t, seed),
                    _ => p.wash(t, w, h),
                }
            }
        }
        dc.SetTransform(&before);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    w: windows::Win32::Foundation::WPARAM,
    l: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, w, l)
}

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// A pale tint of the accent: the hot centre of a glow.
fn pale(rgb: u32) -> u32 {
    let ch = |s: u32| ((rgb >> s & 0xFF) + 2 * 0xFF) / 3;
    ch(16) << 16 | ch(8) << 8 | ch(0)
}

fn colour(rgb: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: (rgb >> 16 & 0xFF) as f32 / 255.0,
        g: (rgb >> 8 & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a: a.clamp(0.0, 1.0),
    }
}

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// The six effects, each from the top-left corner at (0, 0), `t` running 0..=1.
struct Pen<'a> {
    dc: &'a ID2D1DeviceContext,
    accent: u32,
}

impl Pen<'_> {
    fn solid(&self, rgb: u32, a: f32) -> Option<ID2D1Brush> {
        unsafe { self.dc.CreateSolidColorBrush(&colour(rgb, a), None).ok().map(|b| b.into()) }
    }

    fn stops(&self, stops: &[(f32, u32, f32)]) -> Option<windows::Win32::Graphics::Direct2D::ID2D1GradientStopCollection1> {
        let stops: Vec<D2D1_GRADIENT_STOP> =
            stops.iter().map(|&(position, rgb, a)| D2D1_GRADIENT_STOP { position, color: colour(rgb, a) }).collect();
        unsafe {
            self.dc
                .CreateGradientStopCollection(
                    &stops,
                    D2D1_COLOR_SPACE_SRGB,
                    D2D1_COLOR_SPACE_SRGB,
                    D2D1_BUFFER_PRECISION_8BPC_UNORM,
                    D2D1_EXTEND_MODE_CLAMP,
                    D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
                )
                .ok()
        }
    }

    fn radial(&self, r: f32, stops: &[(f32, u32, f32)]) -> Option<ID2D1Brush> {
        let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center: v(0.0, 0.0),
            gradientOriginOffset: v(0.0, 0.0),
            radiusX: r,
            radiusY: r,
        };
        unsafe { self.dc.CreateRadialGradientBrush(&props, None, &self.stops(stops)?).ok().map(|b| b.into()) }
    }

    fn fill(&self, x: f32, y: f32, w: f32, h: f32, brush: &ID2D1Brush) {
        unsafe { self.dc.FillRectangle(&D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, brush) }
    }

    /// A ring around the corner with a soft bloom: the same stroke, wider and fainter, twice under it.
    fn bloom_ring(&self, r: f32, width: f32, a: f32, rgb: u32) {
        let e = D2D1_ELLIPSE { point: v(0.0, 0.0), radiusX: r, radiusY: r };
        for (k, fade) in [(5.0, 0.10), (2.5, 0.22), (1.0, 1.0)] {
            if let Some(b) = self.solid(rgb, a * fade) {
                unsafe { self.dc.DrawEllipse(&e, &b, width * k, None) };
            }
        }
    }

    fn ripple(&self, t: f32, w: f32, h: f32) {
        let reach = w.min(h) * 0.45;
        for i in 0..3 {
            let k = ((t - i as f32 * 0.15) / 0.7).clamp(0.0, 1.0);
            if k > 0.0 && k < 1.0 {
                self.bloom_ring(ease(k) * reach, 6.0 * (1.0 - k) + 1.0, (1.0 - k) * 0.85, self.accent);
            }
        }
    }

    fn glow(&self, t: f32) {
        let a = (std::f32::consts::PI * t).sin();
        let r = 260.0 * (0.6 + 0.4 * ease(t));
        if let Some(b) = self.radial(r, &[(0.0, pale(self.accent), 0.9 * a), (0.3, self.accent, 0.5 * a), (1.0, self.accent, 0.0)]) {
            self.fill(0.0, 0.0, r, r, &b);
        }
    }

    fn sweep(&self, t: f32, w: f32, h: f32) {
        let a = 1.0 - t * t;
        for (len, across) in [(w, true), (h, false)] {
            let head = ease(t) * len;
            let tail = (head - len * 0.25).max(0.0);
            let (from, to) = if across { (v(tail, 0.0), v(head, 0.0)) } else { (v(0.0, tail), v(0.0, head)) };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: from, endPoint: to };
            for (thick, fade) in [(12.0, 0.25), (3.0, 1.0)] {
                let Some(stops) = self.stops(&[(0.0, self.accent, 0.0), (1.0, pale(self.accent), a * fade)]) else { continue };
                let Ok(b) = (unsafe { self.dc.CreateLinearGradientBrush(&props, None, &stops) }) else { continue };
                let b: ID2D1Brush = b.into();
                match across {
                    true => self.fill(tail, 0.0, head - tail, thick, &b),
                    false => self.fill(0.0, tail, thick, head - tail, &b),
                }
            }
        }
    }

    fn arc(&self, t: f32) {
        const R: f32 = 34.0;
        let quarter = |from: f32, to: f32, a: f32, width: f32| {
            let Some(b) = self.solid(self.accent, a) else { return };
            let steps = 24;
            let at = |s: usize| {
                let ang = from + (to - from) * s as f32 / steps as f32;
                v(R * ang.cos(), R * ang.sin())
            };
            for s in 0..steps {
                unsafe { self.dc.DrawLine(at(s), at(s + 1), &b, width, None) };
            }
        };
        let k = (t / 0.75).min(1.0);
        quarter(0.0, std::f32::consts::FRAC_PI_2, 0.25, 4.0);
        quarter(0.0, std::f32::consts::FRAC_PI_2 * k, 1.0, 4.0);
        if t > 0.75 {
            let f = (t - 0.75) / 0.25;
            self.bloom_ring(R + f * 40.0, 2.0, 1.0 - f, self.accent);
        }
    }

    fn sparks(&self, t: f32, seed: u32) {
        let mut s = seed;
        let mut rnd = || {
            // xorshift: a fixed scatter per flash, no crate for it.
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s % 10_000) as f32 / 10_000.0
        };
        for _ in 0..26 {
            let (ang, speed, size) = (rnd() * std::f32::consts::FRAC_PI_2, 90.0 + rnd() * 130.0, 1.0 + rnd() * 2.0);
            let d = ease(t) * speed;
            let e = D2D1_ELLIPSE { point: v(ang.cos() * d, ang.sin() * d), radiusX: size * (1.0 - t * 0.5), radiusY: size * (1.0 - t * 0.5) };
            if let Some(b) = self.solid(pale(self.accent), 1.0 - t) {
                unsafe { self.dc.FillEllipse(&e, &b) };
            }
        }
    }

    fn wash(&self, t: f32, w: f32, h: f32) {
        let r = ease(t) * (w * w + h * h).sqrt();
        let a = 0.28 * (1.0 - t);
        if r < 1.0 {
            return;
        }
        if let Some(b) = self.radial(r, &[(0.0, self.accent, a * 0.4), (0.6, self.accent, a * 0.4), (0.9, self.accent, a), (1.0, self.accent, 0.0)]) {
            self.fill(0.0, 0.0, w, h, &b);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pale;

    #[test]
    fn the_pale_tint_moves_each_channel_two_thirds_to_white() {
        assert_eq!(pale(0x000000), 0xAAAAAA);
        assert_eq!(pale(0xFFFFFF), 0xFFFFFF);
        assert_eq!(pale(0x3060FF), 0xBACAFF);
    }
}
