//! **The Frame shell's painter**: the verbs caelestia's look needs that the Kit does not
//! have - filled outlines (the band and the drawers, with their fillets), a drop shadow of
//! the whole shape, type in any face and size (written upward too), Material Symbols icons
//! by name, pictures from premultiplied pixels, arcs for gauges, and opacity layers for
//! fades. Everything runs on the render thread, on the one device context, at 96 DPI in
//! device pixels (the frame is laid out in device pixels by the model).
//!
//! **Fonts.** caelestia draws with Google Sans Flex, Rubik and Material Symbols Rounded.
//! None of them ships with Windows and none is shipped here; whatever `.ttf`/`.otf` files
//! are in `.\data\fonts\` are loaded privately (never installed) and used when they hold
//! those families. Otherwise the system's Segoe UI Variable and Segoe Fluent Icons stand in,
//! through [`fluent`]'s name map.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::core::{Interface, HSTRING, PCWSTR};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_COLOR_F, D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED, D2D1_FILL_MODE_ALTERNATE, D2D1_FILL_MODE_WINDING,
    D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED,
};
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1Shadow, ID2D1Bitmap1, ID2D1DeviceContext, ID2D1Factory, ID2D1Geometry, ID2D1PathGeometry,
    ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL,
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, D2D1_COMBINE_MODE_EXCLUDE, D2D1_COMBINE_MODE_UNION, D2D1_CAP_STYLE_ROUND, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1, D2D1_PROPERTY_TYPE_FLOAT,
    D2D1_PROPERTY_TYPE_VECTOR4, D2D1_ROUNDED_RECT, D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION, D2D1_SHADOW_PROP_COLOR,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
    ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteFactory3, IDWriteFactory5, IDWriteFontCollection, IDWriteTextFormat, IDWriteTextFormat3, IDWriteTextLayout,
    DWRITE_AUTOMATIC_FONT_AXES_OPTICAL_SIZE, DWRITE_FONT_AXIS_TAG, DWRITE_FONT_AXIS_VALUE,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows_numerics::{Matrix3x2, Vector2};

use crate::model::frame::{Box2, Cmd, Outline};
use crate::shell::paint::Kit;

// ------------------------------------------------------------------------------ fonts

/// Which face a run of text is set in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// caelestia's Google Sans Flex; Segoe UI Variable here when it is absent.
    Sans,
    /// The clock and workspace labels: Rubik; Segoe UI Variable Display otherwise.
    Rubik,
    /// CaskaydiaCove / Cascadia Mono.
    Mono,
    /// Material Symbols Rounded; Segoe Fluent Icons (through [`fluent`]) otherwise.
    Icons,
    /// The system's Segoe UI Variable Text: the preset styles' face, and the scheme's fallback.
    Segoe,
}

struct Fonts {
    private: Option<IDWriteFontCollection>,
    sans: &'static str,
    rubik: &'static str,
    mono: &'static str,
    /// Whether Material Symbols Rounded is loaded - icons are then ligature names.
    material: bool,
}

thread_local! {
    static FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
    static FORMATS: RefCell<HashMap<(Face, u32, u16, u8, u32), IDWriteTextFormat>> = RefCell::new(HashMap::new());
    static BITMAPS: RefCell<Vec<(String, ID2D1Bitmap1)>> = const { RefCell::new(Vec::new()) };
    static ROUND_CAP: RefCell<Option<ID2D1StrokeStyle>> = const { RefCell::new(None) };
}

fn has_family(c: &IDWriteFontCollection, name: &str) -> bool {
    let mut index = 0u32;
    let mut exists = windows::core::BOOL(0);
    unsafe { c.FindFamilyName(&HSTRING::from(name), &mut index, &mut exists) }.is_ok() && exists.as_bool()
}

fn load_fonts(dwrite: &IDWriteFactory) -> Fonts {
    let dir = crate::shell::log::data_dir().join("fonts");
    let private: Option<IDWriteFontCollection> = (|| {
        let f5: IDWriteFactory5 = dwrite.cast().ok()?;
        let f3: IDWriteFactory3 = dwrite.cast().ok()?;
        let builder = unsafe { f5.CreateFontSetBuilder() }.ok()?;
        let mut any = false;
        for entry in std::fs::read_dir(&dir).ok()?.flatten() {
            let p = entry.path();
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if ext != "ttf" && ext != "otf" {
                continue;
            }
            if let Ok(file) = unsafe { dwrite.CreateFontFileReference(&HSTRING::from(p.as_os_str()), None) } {
                if unsafe { builder.AddFontFile(&file) }.is_ok() {
                    any = true;
                }
            }
        }
        if !any {
            return None;
        }
        let set = unsafe { builder.CreateFontSet() }.ok()?;
        let c = unsafe { f3.CreateFontCollectionFromFontSet(&set) }.ok()?;
        c.cast().ok()
    })();
    let has = |n: &str| private.as_ref().is_some_and(|c| has_family(c, n));
    let sans = if has("Google Sans Flex") {
        "Google Sans Flex"
    } else if has("Google Sans") {
        "Google Sans"
    } else {
        "Segoe UI Variable Text"
    };
    let rubik = if has("Rubik") { "Rubik" } else { "Segoe UI Variable Display" };
    let mono = if has("CaskaydiaCove NF") { "CaskaydiaCove NF" } else { "Cascadia Mono" };
    let material = has("Material Symbols Rounded");
    Fonts { private, sans, rubik, mono, material }
}

fn with_fonts<R>(dwrite: &IDWriteFactory, f: impl FnOnce(&Fonts) -> R) -> R {
    FONTS.with(|cell| {
        if cell.borrow().is_none() {
            *cell.borrow_mut() = Some(load_fonts(dwrite));
        }
        f(cell.borrow().as_ref().unwrap())
    })
}

/// Whether icons are drawn with Material Symbols (true) or the Fluent stand-ins.
pub fn material_icons(kit: &Kit) -> bool {
    with_fonts(kit.dwrite(), |f| f.material)
}

/// Text alignment inside the box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

/// One run's style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Font {
    pub face: Face,
    /// Size in device pixels.
    pub size: f32,
    /// 100..900.
    pub weight: u16,
    /// Material Symbols' `FILL` axis at 1 (a selected tab's glyph).
    pub fill: bool,
}

impl Font {
    pub const fn new(face: Face, size: f32, weight: u16) -> Font {
        Font { face, size, weight, fill: false }
    }
}

/// `DWRITE_MAKE_FONT_AXIS_TAG`.
const fn axis(t: &[u8; 4]) -> DWRITE_FONT_AXIS_TAG {
    DWRITE_FONT_AXIS_TAG(u32::from_le_bytes(*t))
}

fn format(kit: &Kit, font: Font, align: Align, wrap: bool) -> Option<IDWriteTextFormat> {
    let key = (font.face, (font.size * 4.0).round() as u32, font.weight, (align as u8) | ((wrap as u8) << 4) | ((font.fill as u8) << 5), crate::shell::skin::drawing().map_or(0, |(k, _)| k as u32));
    if let Some(f) = FORMATS.with(|m| m.borrow().get(&key).cloned()) {
        return Some(f);
    }
    let dwrite = kit.dwrite();
    let worn = crate::shell::skin::drawing().map(|d| d.0);
    let made = with_fonts(dwrite, |fonts| -> Option<IDWriteTextFormat> {
        // Stickers is typed on one machine throughout.
        let font = if worn == Some(crate::model::skin::Skin::Stickers) && font.face != Face::Icons { Font { face: Face::Mono, ..font } } else { font };
        let (family, private) = match font.face {
            Face::Sans => (fonts.sans, fonts.sans != "Segoe UI Variable Text"),
            Face::Rubik => (fonts.rubik, fonts.rubik == "Rubik"),
            Face::Mono => (fonts.mono, fonts.mono != "Cascadia Mono"),
            Face::Segoe => ("Segoe UI Variable Text", false),
            Face::Icons => {
                if fonts.material {
                    ("Material Symbols Rounded", true)
                } else {
                    (crate::shell::icon_font::family(), false)
                }
            }
        };
        // On a skin a panel is set in the bar's own face, figures and all: one shell, one hand.
        let own = worn.filter(|k| !k.own() && matches!(font.face, Face::Sans | Face::Rubik | Face::Segoe)).map(|_| if font.size > 26.0 { "Segoe UI Variable Display" } else { "Segoe UI Variable Text" });
        let collection = if private && own.is_none() { fonts.private.clone() } else { None };
        let family = HSTRING::from(own.unwrap_or(family));
        let fmt = unsafe {
            dwrite.CreateTextFormat(
                &family,
                collection.as_ref(),
                DWRITE_FONT_WEIGHT(font.weight as i32),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font.size.max(1.0),
                windows::core::w!("en-us"),
            )
        }
        .ok()?;
        unsafe {
            let _ = fmt.SetTextAlignment(match align {
                Align::Start => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP });
            if !wrap {
                if let Ok(sign) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
                    let t = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                    let _ = fmt.SetTrimming(&t, &sign);
                }
            }
            // Variable fonts as caelestia sets them: the optical size follows the pixel size,
            // and a selected icon is filled.
            if let Ok(f3) = fmt.cast::<IDWriteTextFormat3>() {
                let _ = f3.SetAutomaticFontAxes(DWRITE_AUTOMATIC_FONT_AXES_OPTICAL_SIZE);
                if font.fill {
                    let v = [
                        DWRITE_FONT_AXIS_VALUE { axisTag: axis(b"FILL"), value: 1.0 },
                        DWRITE_FONT_AXIS_VALUE { axisTag: axis(b"wght"), value: font.weight as f32 },
                    ];
                    let _ = f3.SetFontAxisValues(&v);
                }
            }
        }
        Some(fmt)
    })?;
    FORMATS.with(|m| m.borrow_mut().insert(key, made.clone()));
    Some(made)
}

fn layout(kit: &Kit, s: &str, font: Font, align: Align, w: f32, h: f32, wrap: bool) -> Option<IDWriteTextLayout> {
    kit.laid(s, &format(kit, font, align, wrap)?, w.max(1.0), h.max(1.0))
}

// ------------------------------------------------------------------------------ colour

pub fn colour(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}

/// `a` mixed toward `b` by `t`.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let x = ((a >> s) & 0xFF) as f32;
        let y = ((b >> s) & 0xFF) as f32;
        ((x + (y - x) * t).round() as u32) << s
    };
    ch(16) | ch(8) | ch(0)
}

fn brush(dc: &ID2D1DeviceContext, rgb: u32, alpha: f32) -> Option<ID2D1SolidColorBrush> {
    unsafe { dc.CreateSolidColorBrush(&colour(rgb, alpha), None) }.ok()
}

fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

fn rect(b: &Box2) -> D2D_RECT_F {
    D2D_RECT_F { left: b.l, top: b.t, right: b.r, bottom: b.b }
}

// ------------------------------------------------------------------------------ shapes

fn factory(kit: &Kit) -> Option<ID2D1Factory> {
    unsafe { kit.dc().GetFactory() }.ok()
}

/// An outline as Direct2D geometry; figures alternate (the band's hole is a hole).
pub fn geometry(kit: &Kit, outline: &Outline, winding: bool) -> Option<ID2D1PathGeometry> {
    let path = unsafe { factory(kit)?.CreatePathGeometry() }.ok()?;
    let sink = unsafe { path.Open() }.ok()?;
    unsafe {
        sink.SetFillMode(if winding { D2D1_FILL_MODE_WINDING } else { D2D1_FILL_MODE_ALTERNATE });
        let mut open = false;
        for c in outline {
            match *c {
                Cmd::Move(x, y) => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    }
                    sink.BeginFigure(v(x, y), D2D1_FIGURE_BEGIN_FILLED);
                    open = true;
                }
                Cmd::Line(x, y) => sink.AddLine(v(x, y)),
                Cmd::Arc { x, y, r, cw } => {
                    if r <= 0.01 {
                        sink.AddLine(v(x, y));
                    } else {
                        let seg = D2D1_ARC_SEGMENT {
                            point: v(x, y),
                            size: D2D_SIZE_F { width: r, height: r },
                            rotationAngle: 0.0,
                            sweepDirection: if cw { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                            arcSize: D2D1_ARC_SIZE_SMALL,
                        };
                        sink.AddArc(&seg);
                    }
                }
                Cmd::Close => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        }
        sink.Close().ok()?;
    }
    Some(path)
}

pub fn fill_geometry(kit: &Kit, g: &ID2D1PathGeometry, rgb: u32, alpha: f32) {
    if let Some(b) = brush(kit.dc(), rgb, alpha) {
        unsafe { kit.dc().FillGeometry(g, &b, None) };
    }
}

/// An outline's lines, stroked `width` with round caps and joins.
pub fn stroke_outline(kit: &Kit, outline: &Outline, width: f32, rgb: u32, alpha: f32) {
    if let (Some(g), Some(b)) = (geometry(kit, outline, false), brush(kit.dc(), rgb, alpha)) {
        let style = round_cap(kit);
        unsafe { kit.dc().DrawGeometry(&g, &b, width, style.as_ref()) };
    }
}

pub fn fill_outline(kit: &Kit, outline: &Outline, rgb: u32, alpha: f32) {
    if let Some(g) = geometry(kit, outline, false) {
        fill_geometry(kit, &g, rgb, alpha);
    }
}

/// A name for a shape and what is made of it ([`Kit::effect`]).
pub fn key_of(outlines: &[&Outline], with: &[f32]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    let mut put = |v: &[f32]| v.iter().for_each(|x| x.to_bits().hash(&mut h));
    for o in outlines {
        for c in o.iter() {
            match *c {
                Cmd::Move(x, y) => put(&[0.0, x, y]),
                Cmd::Line(x, y) => put(&[1.0, x, y]),
                Cmd::Arc { x, y, r, cw } => put(&[2.0, x, y, r, cw as u8 as f32]),
                Cmd::Close => put(&[3.0]),
            }
        }
        put(&[4.0]);
    }
    put(with);
    h.finish()
}

/// The card keeps what `e` made of its input rather than making it again for each frame.
fn keep(e: &windows::Win32::Graphics::Direct2D::ID2D1Effect) -> windows::core::Result<()> {
    use windows::Win32::Graphics::Direct2D::{D2D1_PROPERTY_CACHED, D2D1_PROPERTY_TYPE_BOOL};
    unsafe { e.SetValue(D2D1_PROPERTY_CACHED.0 as u32, D2D1_PROPERTY_TYPE_BOOL, &1i32.to_le_bytes()) }
}

/// **A shape's drop shadow**: `shape` blurred, in `rgb` at `alpha`, under everything. Drawn at half
/// resolution - a blur hides the difference and it quarters the cost - and only over `area` (device px),
/// which bounds the shape and its blur. `key` names the shape ([`key_of`]).
pub fn shadow(kit: &Kit, key: u64, shape: impl FnOnce() -> Option<ID2D1PathGeometry>, area: Box2, blur: f32, rgb: u32, alpha: f32) {
    // On whole cells of the half-size picture.
    let area = Box2::new((area.l / 2.0).floor() * 2.0, (area.t / 2.0).floor() * 2.0, (area.r / 2.0).ceil() * 2.0, (area.b / 2.0).ceil() * 2.0);
    if area.is_empty() {
        return;
    }
    let dc = kit.dc();
    let made = kit.effect(key, || unsafe {
        let Some(shape) = shape() else { return Ok(Vec::new()) };
        let (hw, hh) = (area.w() / 2.0, area.h() / 2.0);
        let mask = dc.CreateCompatibleRenderTarget(
            Some(&D2D_SIZE_F { width: hw, height: hh }),
            Some(&D2D_SIZE_U { width: hw as u32, height: hh as u32 }),
            None,
            D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
        )?;
        let ink = mask.CreateSolidColorBrush(&colour(0xFFFFFF, 1.0), None)?;
        mask.BeginDraw();
        mask.Clear(None);
        mask.SetTransform(&Matrix3x2 { M11: 0.5, M12: 0.0, M21: 0.0, M22: 0.5, M31: -area.l / 2.0, M32: -area.t / 2.0 });
        mask.FillGeometry(&shape, &ink, None);
        mask.EndDraw(None, None)?;
        let effect = dc.CreateEffect(&CLSID_D2D1Shadow)?;
        effect.SetInput(0, &mask.GetBitmap()?, true);
        let sd = blur / 2.0 / 2.0;
        effect.SetValue(D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &sd.to_le_bytes())?;
        let c = colour(rgb, alpha);
        effect.SetValue(
            D2D1_SHADOW_PROP_COLOR.0 as u32,
            D2D1_PROPERTY_TYPE_VECTOR4,
            std::slice::from_raw_parts(&c as *const D2D1_COLOR_F as *const u8, std::mem::size_of::<D2D1_COLOR_F>()),
        )?;
        keep(&effect)?;
        Ok(vec![(effect.GetOutput()?, v(area.l / 2.0, area.t / 2.0))])
    });
    for (picture, at) in made.unwrap_or_default() {
        unsafe {
            let mut old = Matrix3x2::default();
            dc.GetTransform(&mut old);
            dc.SetTransform(&Matrix3x2 { M11: 2.0, M12: 0.0, M21: 0.0, M22: 2.0, M31: old.M31, M32: old.M32 });
            dc.DrawImage(&picture, Some(&at), None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
            dc.SetTransform(&old);
        }
    }
}

/// **Shapes that run together like drops**: all of them as one body of `rgb`, their edges drawn to each
/// other where they come near, with a thin lighter rim and a soft shadow. `area` (device px) bounds them;
/// `pull` is how far they reach for each other; `key` names the shapes ([`key_of`]).
#[allow(clippy::too_many_arguments)]
pub fn drops(kit: &Kit, key: u64, shapes: impl Fn() -> Vec<ID2D1PathGeometry>, area: Box2, pull: f32, rgb: u32, rim: u32, shade: f32) {
    use windows::Win32::Graphics::Direct2D::{
        CLSID_D2D1ColorMatrix, CLSID_D2D1GaussianBlur, D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT, D2D1_COLORMATRIX_PROP_COLOR_MATRIX, D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION,
        D2D1_PROPERTY_TYPE_BOOL, D2D1_PROPERTY_TYPE_MATRIX_5X4,
    };
    let area = Box2::new(area.l.floor(), area.t.floor(), area.r.ceil(), area.b.ceil());
    if area.is_empty() {
        return;
    }
    let dc = kit.dc();
    let made = kit.effect(key, || {
        let mut out = Vec::new();
        unsafe {
            let mask = dc.CreateCompatibleRenderTarget(
                Some(&D2D_SIZE_F { width: area.w(), height: area.h() }),
                Some(&D2D_SIZE_U { width: area.w() as u32, height: area.h() as u32 }),
                None,
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )?;
            let ink = mask.CreateSolidColorBrush(&colour(0xFFFFFF, 1.0), None)?;
            mask.BeginDraw();
            mask.Clear(None);
            mask.SetTransform(&Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: -area.l, M32: -area.t });
            shapes().iter().for_each(|g| mask.FillGeometry(g, &ink, None));
            mask.EndDraw(None, None)?;
            let soft = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            soft.SetInput(0, &mask.GetBitmap()?, true);
            soft.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &pull.to_le_bytes())?;
            // What is more than half there is all there: the blur's half line is the shapes' own edge, and
            // between two that are near it is a neck. `out` moves the line outward, in shares of the ramp.
            let body = |rgb: u32, out: f32| -> windows::core::Result<windows::Win32::Graphics::Direct2D::ID2D1Effect> {
                let e = dc.CreateEffect(&CLSID_D2D1ColorMatrix)?;
                e.SetInput(0, &soft.GetOutput()?, true);
                let c = colour(rgb, 1.0);
                let k = 1.9 * pull;
                #[rustfmt::skip]
                let m: [f32; 20] = [
                    0.0, 0.0, 0.0, 0.0,
                    0.0, 0.0, 0.0, 0.0,
                    0.0, 0.0, 0.0, 0.0,
                    0.0, 0.0, 0.0, k,
                    c.r, c.g, c.b, (1.0 - k) / 2.0 + out,
                ];
                let bytes: Vec<u8> = m.iter().flat_map(|v| v.to_le_bytes()).collect();
                e.SetValue(D2D1_COLORMATRIX_PROP_COLOR_MATRIX.0 as u32, D2D1_PROPERTY_TYPE_MATRIX_5X4, &bytes)?;
                e.SetValue(D2D1_COLORMATRIX_PROP_CLAMP_OUTPUT.0 as u32, D2D1_PROPERTY_TYPE_BOOL, &1i32.to_le_bytes())?;
                keep(&e)?;
                Ok(e)
            };
            let solid = body(rgb, 0.0)?;
            let at = v(area.l, area.t);
            if shade > 0.0 {
                let e = dc.CreateEffect(&CLSID_D2D1Shadow)?;
                e.SetInput(0, &solid.GetOutput()?, true);
                e.SetValue(D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &(pull * 1.1).to_le_bytes())?;
                let c = colour(0, shade);
                e.SetValue(D2D1_SHADOW_PROP_COLOR.0 as u32, D2D1_PROPERTY_TYPE_VECTOR4, std::slice::from_raw_parts(&c as *const D2D1_COLOR_F as *const u8, std::mem::size_of::<D2D1_COLOR_F>()))?;
                keep(&e)?;
                out.push((e.GetOutput()?, v(at.X, at.Y + pull * 0.6)));
            }
            for e in [body(rim, 0.95)?, solid] {
                out.push((e.GetOutput()?, at));
            }
        }
        Ok(out)
    });
    match made {
        Ok(made) => made.iter().for_each(|(picture, at)| unsafe {
            dc.DrawImage(picture, Some(at), None, D2D1_INTERPOLATION_MODE_LINEAR, D2D1_COMPOSITE_MODE_SOURCE_OVER);
        }),
        // A card that will not take the effect gets the shapes as they are.
        Err(_) => shapes().iter().for_each(|g| fill_geometry(kit, g, rgb, 1.0)),
    }
}

/// **The union of `shapes`**, one path: filled translucent, overlapping shapes would show
/// their overlap twice.
pub fn union(kit: &Kit, shapes: &[ID2D1PathGeometry]) -> Option<ID2D1PathGeometry> {
    let f = factory(kit)?;
    let mut acc: ID2D1Geometry = shapes.first()?.cast().ok()?;
    for g in &shapes[1..] {
        let path = unsafe { f.CreatePathGeometry() }.ok()?;
        let sink = unsafe { path.Open() }.ok()?;
        unsafe {
            acc.CombineWithGeometry(g, D2D1_COMBINE_MODE_UNION, None, 0.25, &sink).ok()?;
            sink.Close().ok()?;
        }
        acc = path.cast().ok()?;
    }
    acc.cast().ok()
}

/// Everything of a `w` x `h` surface outside `shape`: a translucent shape's shadow is drawn
/// only there, or it shows through the shape as a blur along its edges.
pub fn outside(kit: &Kit, shape: &ID2D1PathGeometry, w: f32, h: f32) -> Option<ID2D1Geometry> {
    let f = factory(kit)?;
    let all = unsafe { f.CreateRectangleGeometry(&D2D_RECT_F { left: 0.0, top: 0.0, right: w, bottom: h }) }.ok()?;
    let path = unsafe { f.CreatePathGeometry() }.ok()?;
    let sink = unsafe { path.Open() }.ok()?;
    unsafe {
        all.CombineWithGeometry(shape, D2D1_COMBINE_MODE_EXCLUDE, None, 0.25, &sink).ok()?;
        sink.Close().ok()?;
    }
    path.cast().ok()
}

/// **A card on a skin**, for a fill in its surface colour: a breath of light on the glass, and along
/// its edge the same light the glass has.
fn plate(kit: &Kit, b: &Box2, r: f32) -> bool {
    if crate::shell::skin::drawing().is_none() {
        return false;
    }
    if crate::shell::skin::shaded() {
        raw_rrect(kit, b, r, 0xFFFFFF, 0.07);
        crate::shell::dress::lip(kit, *b, r, 0.40);
    } else {
        crate::shell::dress::card(kit, &crate::shell::dress::now(), *b, r);
    }
    true
}

pub fn fill_rrect(kit: &Kit, b: Box2, radius: f32, rgb: u32, alpha: f32) {
    if b.is_empty() || alpha <= 0.0 {
        return;
    }
    let r = radius.min(b.w() / 2.0).min(b.h() / 2.0).max(0.0);
    let card = alpha >= 1.0 && crate::shell::skin::drawing().is_some_and(|(_, c)| c.surface == rgb);
    if !(card && plate(kit, &b, r)) {
        raw_rrect(kit, &b, r, rgb, alpha);
    }
}

fn raw_rrect(kit: &Kit, b: &Box2, r: f32, rgb: u32, alpha: f32) {
    if let Some(br) = brush(kit.dc(), rgb, alpha) {
        let rr = D2D1_ROUNDED_RECT { rect: rect(b), radiusX: r, radiusY: r };
        unsafe { kit.dc().FillRoundedRectangle(&rr, &br) };
    }
}

pub fn stroke_rrect(kit: &Kit, b: Box2, radius: f32, width: f32, rgb: u32, alpha: f32) {
    let r = radius.min(b.w() / 2.0).min(b.h() / 2.0).max(0.0);
    if let Some(br) = brush(kit.dc(), rgb, alpha) {
        let rr = D2D1_ROUNDED_RECT { rect: rect(&b), radiusX: r, radiusY: r };
        unsafe { kit.dc().DrawRoundedRectangle(&rr, &br, width, None) };
    }
}

pub fn fill_circle(kit: &Kit, cx: f32, cy: f32, r: f32, rgb: u32, alpha: f32) {
    if let Some(br) = brush(kit.dc(), rgb, alpha) {
        let e = D2D1_ELLIPSE { point: v(cx, cy), radiusX: r, radiusY: r };
        unsafe { kit.dc().FillEllipse(&e, &br) };
    }
}

pub fn line(kit: &Kit, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, rgb: u32, alpha: f32, round: bool) {
    if let Some(br) = brush(kit.dc(), rgb, alpha) {
        let style = if round { round_cap(kit) } else { None };
        unsafe { kit.dc().DrawLine(v(x0, y0), v(x1, y1), &br, width, style.as_ref()) };
    }
}

fn round_cap(kit: &Kit) -> Option<ID2D1StrokeStyle> {
    ROUND_CAP.with(|c| {
        if c.borrow().is_none() {
            let props = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: windows::Win32::Graphics::Direct2D::D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            let made = factory(kit).and_then(|f| unsafe { f.CreateStrokeStyle(&props, None) }.ok());
            *c.borrow_mut() = made;
        }
        c.borrow().clone()
    })
}

/// An arc of a circle centred at (`cx`, `cy`), from `start` degrees (0 = 3 o'clock,
/// clockwise on screen) sweeping `sweep` degrees, stroked `width` with round caps.
pub fn arc(kit: &Kit, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, width: f32, rgb: u32, alpha: f32) {
    if sweep.abs() < 0.05 || alpha <= 0.0 {
        return;
    }
    let pt = |deg: f32| {
        let a = deg.to_radians();
        v(cx + r * a.cos(), cy + r * a.sin())
    };
    let Some(f) = factory(kit) else { return };
    let Ok(path) = (unsafe { f.CreatePathGeometry() }) else { return };
    let Ok(sink) = (unsafe { path.Open() }) else { return };
    unsafe {
        sink.BeginFigure(pt(start), windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_BEGIN_HOLLOW);
        // Two halves, so a sweep over 180 degrees never asks for the large-arc flag.
        let mid = start + sweep / 2.0;
        for end in [mid, start + sweep] {
            let seg = D2D1_ARC_SEGMENT {
                point: pt(end),
                size: D2D_SIZE_F { width: r, height: r },
                rotationAngle: 0.0,
                sweepDirection: if sweep > 0.0 { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                arcSize: D2D1_ARC_SIZE_SMALL,
            };
            sink.AddArc(&seg);
        }
        sink.EndFigure(windows::Win32::Graphics::Direct2D::Common::D2D1_FIGURE_END_OPEN);
        if sink.Close().is_err() {
            return;
        }
    }
    if let Some(br) = brush(kit.dc(), rgb, alpha) {
        let style = round_cap(kit);
        unsafe { kit.dc().DrawGeometry(&path, &br, width, style.as_ref()) };
    }
}

// ------------------------------------------------------------------------------ layers

/// Draw `draw` at `opacity`, optionally clipped to a geometry.
pub fn layer(kit: &Kit, opacity: f32, mask: Option<&ID2D1Geometry>, draw: impl FnOnce()) {
    if opacity <= 0.001 {
        return;
    }
    if opacity >= 0.999 && mask.is_none() {
        draw();
        return;
    }
    // No larger than what it is cut to: without bounds a layer is the whole monitor's, cleared and laid over.
    let all = D2D_RECT_F { left: -1.0e6, top: -1.0e6, right: 1.0e6, bottom: 1.0e6 };
    let params = D2D1_LAYER_PARAMETERS1 {
        contentBounds: mask.and_then(|m| unsafe { m.GetBounds(None) }.ok()).unwrap_or(all),
        geometricMask: std::mem::ManuallyDrop::new(mask.cloned()),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 },
        opacity: opacity.clamp(0.0, 1.0),
        opacityBrush: std::mem::ManuallyDrop::new(None),
        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
    };
    unsafe {
        kit.dc().PushLayer(&params, None);
        draw();
        kit.dc().PopLayer();
        // The geometry handed to the layer is ours to release.
        let _ = std::mem::ManuallyDrop::into_inner(params.geometricMask);
    }
}

/// **Draw `draw` grown or shrunk by `k` about `about`, at `opacity`, as a picture of itself**: drawn at its
/// own size, where its letters are already cut, and resized by the card. Drawn straight at each frame's
/// own size every letter was cut anew, half of a frame with a dozen things on their way. `area` (device
/// px) holds all it draws. No clip or layer may be open. `false`: the card has no room, nothing is drawn.
pub fn pictured(kit: &Kit, id: (&'static str, usize), area: Box2, opacity: f32, k: f32, about: (f32, f32), draw: &mut dyn FnMut()) -> bool {
    let area = Box2::new(area.l.floor(), area.t.floor(), area.r.ceil(), area.b.ceil());
    let dc = kit.dc();
    let (Some(canvas), Ok(target)) = (kit.canvas(id, area.w().max(1.0) as u32, area.h().max(1.0) as u32), unsafe { dc.GetTarget() }) else { return false };
    unsafe {
        let mut old = Matrix3x2::default();
        dc.GetTransform(&mut old);
        dc.SetTarget(&canvas);
        dc.SetTransform(&Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: -area.l, M32: -area.t });
        dc.Clear(None);
        draw();
        dc.SetTarget(&target);
        dc.SetTransform(&old);
    }
    transformed(kit, 0.0, 0.0, k, about.0, about.1, || unsafe {
        dc.DrawBitmap(&canvas, Some(&rect(&area)), opacity, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
    });
    true
}

/// Draw `draw` clipped to a rounded rectangle.
pub fn clip_rrect(kit: &Kit, b: Box2, radius: f32, draw: impl FnOnce()) {
    let r = radius.min(b.w() / 2.0).min(b.h() / 2.0).max(0.0);
    let g = factory(kit).and_then(|f| {
        let rr = D2D1_ROUNDED_RECT { rect: rect(&b), radiusX: r, radiusY: r };
        unsafe { f.CreateRoundedRectangleGeometry(&rr) }.ok()
    });
    match g.and_then(|g| g.cast::<ID2D1Geometry>().ok()) {
        Some(g) => layer(kit, 1.0 - 1e-4, Some(&g), draw),
        None => draw(),
    }
}

/// Draw `draw` clipped to an axis-aligned rectangle.
pub fn clip(kit: &Kit, b: Box2, draw: impl FnOnce()) {
    unsafe {
        kit.dc().PushAxisAlignedClip(&rect(&b), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        draw();
        kit.dc().PopAxisAlignedClip();
    }
}

/// Draw `draw` moved by (`dx`, `dy`) and scaled by `s` about (`ox`, `oy`).
pub fn transformed(kit: &Kit, dx: f32, dy: f32, s: f32, ox: f32, oy: f32, draw: impl FnOnce()) {
    turned(kit, 0.0, s, (dx, dy), (ox, oy), draw);
}

/// Draw `draw` turned by `deg` and scaled by `s` about `o`, then moved by `by`.
pub fn turned(kit: &Kit, deg: f32, s: f32, by: (f32, f32), (ox, oy): (f32, f32), draw: impl FnOnce()) {
    let (sin, cos) = deg.to_radians().sin_cos();
    let (sin, cos) = (sin * s, cos * s);
    unsafe {
        let mut old = Matrix3x2::default();
        kit.dc().GetTransform(&mut old);
        let m = Matrix3x2 { M11: cos, M12: sin, M21: -sin, M22: cos, M31: ox - ox * cos + oy * sin + by.0, M32: oy - ox * sin - oy * cos + by.1 };
        kit.dc().SetTransform(&mul(&m, &old));
        draw();
        kit.dc().SetTransform(&old);
    }
}

fn mul(a: &Matrix3x2, b: &Matrix3x2) -> Matrix3x2 {
    Matrix3x2 {
        M11: a.M11 * b.M11 + a.M12 * b.M21,
        M12: a.M11 * b.M12 + a.M12 * b.M22,
        M21: a.M21 * b.M11 + a.M22 * b.M21,
        M22: a.M21 * b.M12 + a.M22 * b.M22,
        M31: a.M31 * b.M11 + a.M32 * b.M21 + b.M31,
        M32: a.M31 * b.M12 + a.M32 * b.M22 + b.M32,
    }
}

// ------------------------------------------------------------------------------ text

/// One line (or a wrapped paragraph when `wrap`) in the box, vertically centred.
pub fn text(kit: &Kit, s: &str, b: Box2, font: Font, align: Align, rgb: u32, alpha: f32) {
    text_ex(kit, s, b, font, align, rgb, alpha, false);
}

pub fn text_ex(kit: &Kit, s: &str, b: Box2, font: Font, align: Align, rgb: u32, alpha: f32, wrap: bool) {
    if s.is_empty() || alpha <= 0.0 || b.w() <= 0.0 {
        return;
    }
    let Some(l) = layout(kit, s, font, align, b.w(), b.h(), wrap) else { return };
    if let Some(br) = brush(kit.dc(), rgb, alpha) {
        unsafe { kit.dc().DrawTextLayout(v(b.l, b.t), &l, &br, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) };
    }
}

/// A line written upward (rotated a quarter turn counter-clockwise), centred in `b`:
/// caelestia's active-window title and the "Desktop" label.
pub fn text_up(kit: &Kit, s: &str, b: Box2, font: Font, align: Align, rgb: u32, alpha: f32) {
    if s.is_empty() {
        return;
    }
    // In the rotated frame the box is `b.h()` wide and `b.w()` tall.
    let (w, h) = (b.h(), b.w());
    let Some(l) = layout(kit, s, font, align, w, h, false) else { return };
    let Some(br) = brush(kit.dc(), rgb, alpha) else { return };
    unsafe {
        let mut old = Matrix3x2::default();
        kit.dc().GetTransform(&mut old);
        // Rotate -90 degrees about the origin, then move the rotated box's corner to b's.
        let rot = Matrix3x2 { M11: 0.0, M12: -1.0, M21: 1.0, M22: 0.0, M31: b.l, M32: b.b };
        kit.dc().SetTransform(&mul(&rot, &old));
        kit.dc().DrawTextLayout(v(0.0, 0.0), &l, &br, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
        kit.dc().SetTransform(&old);
    }
}

/// How wide a line would be (and how tall).
pub fn measure(kit: &Kit, s: &str, font: Font) -> (f32, f32) {
    let Some(l) = layout(kit, s, font, Align::Start, 100_000.0, 10_000.0, false) else { return (0.0, 0.0) };
    let mut m = DWRITE_TEXT_METRICS::default();
    if unsafe { l.GetMetrics(&mut m) }.is_ok() {
        (m.widthIncludingTrailingWhitespace, m.height)
    } else {
        (0.0, 0.0)
    }
}

/// A Material Symbols icon by name, centred on (`cx`, `cy`), `size` px.
pub fn icon(kit: &Kit, name: &str, cx: f32, cy: f32, size: f32, rgb: u32, alpha: f32) {
    icon_ex(kit, name, cx, cy, size, rgb, alpha, false);
}

/// The same, filled (a selected tab's glyph) where the shape has a filled form.
pub fn icon_ex(kit: &Kit, name: &str, cx: f32, cy: f32, size: f32, rgb: u32, alpha: f32, filled: bool) {
    icon_in(kit, true, name, cx, cy, size, rgb, alpha, filled);
}

/// The same in the icon set a style token chose: `material` false is Segoe whatever is installed.
pub fn icon_in(kit: &Kit, material: bool, name: &str, cx: f32, cy: f32, size: f32, rgb: u32, alpha: f32, filled: bool) {
    let material = material && material_icons(kit);
    if !material && crate::shell::frame::glyphs::draw(kit, name, cx, cy, size, rgb, alpha, filled) {
        return;
    }
    let glyph: String = if material {
        name.to_string()
    } else {
        match fluent(name) {
            Some(cp) => char::from_u32(cp).map(String::from).unwrap_or_default(),
            None => return,
        }
    };
    // The painters' icon sizes are three quarters of caelestia's (they were set against the
    // vector stand-ins, which fill their box); measured against the video, Material's em is
    // 4/3 of them. Fluent glyphs fill their em a little more than Material's visible part.
    let px = if material { size * 4.0 / 3.0 } else { size * 0.86 };
    let b = Box2::new(cx - px, cy - px, cx + px, cy + px);
    let mut font = Font::new(Face::Icons, px, 400);
    font.fill = filled && material;
    text(kit, &glyph, b, font, Align::Center, rgb, alpha);
}

/// **Segoe Fluent Icons stand-ins for the Material Symbols names the frame uses**, for a
/// machine without Material Symbols Rounded in `.\data\fonts\`. Codepoints from the
/// Segoe Fluent Icons reference; a name with no fair stand-in draws nothing.
pub fn fluent(name: &str) -> Option<u32> {
    Some(match name {
        "dashboard" | "grid_view" => 0xF0E2,
        "queue_music" | "music_note" => 0xEC4F,
        "speed" => 0xEC4A,
        "workspaces" | "view_carousel" => 0xE7C4,
        "power_settings_new" => 0xE7E8,
        "logout" => 0xF3B1,
        "downloading" | "bedtime" | "dark_mode" => 0xE708,
        "cached" | "refresh" => 0xE72C,
        "wifi" | "signal_wifi_4_bar" => 0xE701,
        "network_wifi_3_bar" => 0xE874,
        "network_wifi_2_bar" => 0xE873,
        "network_wifi_1_bar" => 0xE872,
        "wifi_off" | "signal_wifi_off" => 0xEB5E,
        "lan" | "cable" => 0xE839,
        "bluetooth" | "bluetooth_connected" => 0xE702,
        "bluetooth_disabled" => 0xE702,
        "battery_full" => 0xE83F,
        "battery_6_bar" => 0xE859,
        "battery_5_bar" => 0xE857,
        "battery_4_bar" => 0xE855,
        "battery_3_bar" => 0xE853,
        "battery_2_bar" => 0xE851,
        "battery_1_bar" | "battery_0_bar" => 0xE850,
        "battery_charging_full" => 0xE83E,
        "rocket_launch" => 0xE945,
        "balance" => 0xEC4B,
        "energy_savings_leaf" | "eco" => 0xEC0A,
        "calendar_month" | "calendar_today" => 0xE787,
        "volume_up" => 0xE767,
        "volume_down" => 0xE993,
        "volume_mute" => 0xE992,
        "volume_off" | "no_sound" => 0xE74F,
        "brightness_high" | "brightness_6" | "brightness_7" | "light_mode" | "brightness_5" | "brightness_4" => 0xE706,
        "brightness_low" | "brightness_1" | "brightness_2" | "brightness_3" => 0xEC8A,
        "mic" => 0xE720,
        "mic_off" => 0xEC54,
        "search" | "manage_search" => 0xE721,
        "close" => 0xE711,
        "skip_previous" => 0xE892,
        "skip_next" => 0xE893,
        "play_arrow" => 0xE768,
        "pause" => 0xE769,
        "shuffle" => 0xE8B1,
        "repeat" => 0xE8EE,
        "repeat_one" => 0xE8ED,
        "desktop_windows" | "desktop_mac" => 0xE7F4,
        "calculate" | "function" => 0xE8EF,
        "palette" | "colors" => 0xE790,
        "opacity" => 0xEF1F,
        "lock" => 0xE72E,
        "settings" => 0xE713,
        "image" => 0xEB9F,
        "notifications" => 0xEA8F,
        "notifications_off" | "do_not_disturb_on" => 0xE7ED,
        "info" => 0xE946,
        "expand_more" | "keyboard_arrow_down" => 0xE70D,
        "expand_less" | "keyboard_arrow_up" => 0xE70E,
        "chevron_right" => 0xE76C,
        "chevron_left" => 0xE76B,
        "push_pin" | "keep" => 0xE718,
        "visibility" => 0xE890,
        "visibility_off" => 0xED1A,
        "coffee" => 0xEC32,
        "gamepad" | "sports_esports" => 0xE7FC,
        "thermostat" | "device_thermostat" => 0xE9CA,
        "memory" | "developer_board" => 0xE950,
        "memory_alt" => 0xE964,
        "hard_disk" | "hard_drive" => 0xEDA2,
        "person" | "account_circle" => 0xE77B,
        "schedule" | "timer" | "clock_arrow_up" => 0xE916,
        "link" => 0xE71B,
        "notes" => 0xE8D2,
        "code" => 0xE943,
        "description" => 0xE8A5,
        "perm_media" => 0xEB9F,
        "add" => 0xE710,
        "remove" => 0xE738,
        "edit" => 0xE70F,
        "crop_free" => 0xE7A8,
        "monitor" => 0xE7F4,
        "cast" => 0xEC15,
        "bolt" => 0xE945,
        "download" => 0xE896,
        "link_off" => 0xE8A7,
        "favorite" => 0xEB51,
        "apps" => 0xE71D,
        "terminal" => 0xE756,
        "folder" => 0xE8B7,
        "language" | "public" => 0xE774,
        "content_copy" => 0xE8C8,
        "inventory" | "check" => 0xE73E,
        "delete" => 0xE74D,
        "keyboard" => 0xE765,
        "screenshot_monitor" => 0xE7F4,
        "window" | "select_window" | "web_asset" => 0xE737,
        "arrow_upward" => 0xE74A,
        "arrow_downward" => 0xE74B,
        "water_drop" => 0xEB42,
        "air" => 0xEBE7,
        "clear_day" | "sunny" => 0xE706,
        "clear_night" | "nightlight" => 0xE708,
        "cloud" | "partly_cloudy_day" | "partly_cloudy_night" | "foggy" => 0xE753,
        "rainy" | "weather_snowy" | "thunderstorm" => 0xE753,
        _ => return None,
    })
}

// ------------------------------------------------------------------------------ pictures

/// A picture from **premultiplied** BGRA, uploaded once per `key` (a key `slot@version`
/// replaces the slot's older upload), drawn into `dest`, optionally clipped to a circle.
pub fn image(kit: &Kit, key: &str, w: u32, h: u32, bgra: &[u8], dest: Box2, alpha: f32, round: Option<f32>) {
    if w == 0 || h == 0 || bgra.len() < (w * h * 4) as usize || dest.is_empty() {
        return;
    }
    let cached = BITMAPS.with(|b| b.borrow().iter().find(|(k, _)| k == key).map(|(_, x)| x.clone()));
    let bitmap = match cached {
        Some(b) => b,
        None => {
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                colorContext: std::mem::ManuallyDrop::new(None),
            };
            let Ok(b) = (unsafe {
                kit.dc().CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(bgra.as_ptr() as *const _), w * 4, &props)
            }) else {
                return;
            };
            BITMAPS.with(|list| {
                let mut list = list.borrow_mut();
                if let Some((slot, _)) = key.split_once('@') {
                    list.retain(|(k, _)| k.split_once('@').map_or(true, |(s, _)| s != slot));
                }
                // A screenful of pictures is plenty; the oldest go first.
                if list.len() > 256 {
                    list.drain(..64);
                }
                list.push((key.to_string(), b.clone()));
            });
            b
        }
    };
    let draw = || unsafe {
        kit.dc().DrawBitmap(&bitmap, Some(&rect(&dest)), alpha, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
    };
    match round {
        Some(r) => clip_rrect(kit, dest, r, draw),
        None => draw(),
    }
}

/// Forget an uploaded picture.
pub fn forget(key_prefix: &str) {
    BITMAPS.with(|b| b.borrow_mut().retain(|(k, _)| !k.starts_with(key_prefix)));
}

/// Unused import guard for PCWSTR (kept for the icon family call).
#[allow(dead_code)]
fn _pcwstr(_: PCWSTR) {}
