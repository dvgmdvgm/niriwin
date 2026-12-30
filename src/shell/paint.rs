//! **The drawing kit**: one Direct2D device context, one DirectWrite factory, and the
//! handful of verbs every surface of this program is built from.
//!
//! Four facts carry this module, and each of them was paid for by a measurement in the
//! spike the renderer was chosen by (`.scratch/niriwin-look/spec.md`, §1):
//!
//! * **DIP is the unit of every number here.** The context is told the window's DPI once
//!   per frame ([`Kit::frame`]), and after that a `12.0` is twelve logical pixels on any
//!   display. Nothing below this line is a physical pixel - with exactly one exception,
//!   named next, that exists because it must.
//! * **A shadow is a raster, and a raster has its own coordinate system.** The silhouette
//!   the blur runs over is a bitmap, so its size is asked for **in pixels** as well as in
//!   DIP ([`Kit::shadow`]). Getting that wrong draws the shadow at two-thirds of its
//!   card's size at 150 %, with a visible seam down the edge.
//! * **Alpha belongs to the fill, not to the window.** Every verb here takes its own
//!   alpha, and the surface underneath is premultiplied - so a plank is opaque and a veil
//!   is not, on the same window, without either of them being a property of the window.
//! * **A brush is not worth a cache; a text format is.** A solid-colour brush is a few
//!   bytes of CPU state and is made per call. A text format asks DirectWrite for a font
//!   family, so it is made once per (size, weight) and kept.
//!
//! There is no test seam here and none is expected: every line is a Direct2D call, and
//! the spec says so out loud - "Direct2D drawing, DirectWrite layout and hit testing, DPI
//! arithmetic, the focus ring's drawing ... are below the one seam, they have no second
//! seam, and one is not invented for them."

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
    D2D1_COMPOSITE_MODE_SOURCE_OVER, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_RECT_F,
    D2D_SIZE_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    ID2D1Bitmap1, ID2D1DeviceContext, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_BUFFER_PRECISION_8BPC_UNORM,
    D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT, D2D1_COLOR_SPACE_SRGB,
    D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_NO_SNAP,
    D2D1_EXTEND_MODE_CLAMP, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PROPERTY_TYPE_FLOAT,
    D2D1_PROPERTY_TYPE_VECTOR4, D2D1_ROUNDED_RECT, D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION,
    D2D1_SHADOW_PROP_COLOR, CLSID_D2D1Shadow,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, IDWriteTextLayout,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows_numerics::Vector2;

/// **The typeface, and it costs nothing.** Segoe UI Variable is the system's own, so the
/// executable carries no font and the licence question never arises. Where the family is
/// absent DirectWrite falls back on its own; the fallback is a fact of the platform, not
/// a branch of ours.
const FAMILY: PCWSTR = windows::core::w!("Segoe UI Variable");

static LAST_OFFSCREEN_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How long the last [`Kit::offscreen`] frame took to draw, readback excluded.
pub fn last_offscreen_frame_us() -> u64 {
    LAST_OFFSCREEN_US.load(std::sync::atomic::Ordering::Relaxed)
}

/// The two weights the visual language uses. A third would be a decision, and this
/// ticket does not get to make one.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Normal,
    SemiBold,
    /// The system icon font ([`crate::shell::icon_font::family`]) at normal weight.
    Icon,
    /// Cascadia Mono, the monospaced face Windows 11 ships (the bar's `font = "mono"`,
    /// ADR 0008), at normal and at semibold weight.
    Mono,
    MonoBold,
}

const MONO: PCWSTR = windows::core::w!("Cascadia Mono");

/// Where a line sits inside the rectangle it is given. Horizontal alignment is left to
/// the caller's rectangle; the vertical one is worth having, because every row in this
/// program centres its text in a band whose height is derived from something else.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VAlign {
    Top,
    Middle,
}

/// One device context and one DirectWrite factory, for the whole program. Not `Sync`, and
/// deliberately: Direct2D's single-threaded factory is the cheaper one, and every surface
/// of this program draws from the one renderer thread.
pub struct Kit {
    dc: ID2D1DeviceContext,
    dwrite: IDWriteFactory,
    /// Made once per (size, weight), and there are perhaps six of them in the whole
    /// program. `RefCell` rather than a lock: one thread draws.
    formats: RefCell<Vec<(u32, IDWriteTextFormat)>>,
    /// A program's icon, uploaded once and kept - a desktop runs tens of distinct
    /// programs, not thousands. Keyed by the executable's path, lower-cased, exactly
    /// [`crate::shell::icons::icon_for`]'s own cache key, so two columns of one program
    /// share one bitmap ([`Kit::icon`]).
    icons: RefCell<Vec<(String, ID2D1Bitmap1)>>,
    /// **Measured widths, kept** (ADR 0008): a bar frame measures every label, clock and
    /// readout, often twice - once to lay out, once to draw - and a DirectWrite layout per
    /// question is the frame's largest cost. Keyed by text, size and weight; emptied when it
    /// grows past a screenful of distinct strings.
    widths: RefCell<std::collections::HashMap<(String, u32), f32>>,
    /// **Lines laid out, kept** ([`Kit::laid`]): by text, format and box.
    laid: RefCell<std::collections::HashMap<(String, usize, u32, u32), IDWriteTextLayout>>,
    /// Pictures an effect made, and where each is laid ([`Kit::effect`]); the newest last.
    effects: RefCell<Vec<(u64, Laid)>>,
    /// Pictures of things on their way ([`Kit::canvas`]), by name.
    canvases: RefCell<Vec<((&'static str, usize), (u32, u32), ID2D1Bitmap1)>>,
}

type Laid = Vec<(windows::Win32::Graphics::Direct2D::ID2D1Image, Vector2)>;

impl Kit {
    pub fn new(dc: ID2D1DeviceContext) -> Result<Kit, String> {
        let dwrite: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;
        Ok(Kit {
            dc,
            dwrite,
            formats: RefCell::new(Vec::new()),
            icons: RefCell::new(Vec::new()),
            widths: RefCell::new(std::collections::HashMap::new()),
            laid: RefCell::new(std::collections::HashMap::new()),
            effects: RefCell::new(Vec::new()),
            canvases: RefCell::new(Vec::new()),
        })
    }

    /// A picture of `w` x `h` to draw `id` on, the same one each frame it is on its way.
    pub fn canvas(&self, id: (&'static str, usize), w: u32, h: u32) -> Option<ID2D1Bitmap1> {
        let mut kept = self.canvases.borrow_mut();
        if let Some((.., b)) = kept.iter().find(|(k, size, _)| *k == id && *size == (w, h)) {
            return Some(b.clone());
        }
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let size = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U { width: w, height: h };
        let made: ID2D1Bitmap1 = unsafe { self.dc.CreateBitmap(size, None, 0, &props) }.ok()?;
        kept.retain(|(k, ..)| *k != id);
        kept.push((id, (w, h), made.clone()));
        Some(made)
    }

    /// `id` has arrived: its picture is given back.
    pub fn drop_canvas(&self, id: (&'static str, usize)) {
        self.canvases.borrow_mut().retain(|(k, ..)| *k != id);
    }

    /// **What an effect made of a shape, for as long as the shape stands**: a blur's buffer, its graph
    /// and its passes are the dearest thing in a frame, and a body at rest asks for the same one again.
    /// `key` names the shape and all it was made with.
    pub fn effect(&self, key: u64, make: impl FnOnce() -> windows::core::Result<Laid>) -> windows::core::Result<Laid> {
        let mut kept = self.effects.borrow_mut();
        let found = match kept.iter().position(|(k, _)| *k == key) {
            Some(i) => kept.remove(i).1,
            None => make()?,
        };
        // Enough for every body of two monitors; one on its way leaves a new one a frame behind it.
        if kept.len() > 15 {
            kept.remove(0);
        }
        kept.push((key, found.clone()));
        Ok(found)
    }

    /// **One text, laid out once**: a frame draws the same few dozen lines and glyphs as the frame
    /// before it, and shaping them anew was the larger part of every shell's frame. `format` is one
    /// of those kept for the program's life, so its address is its name.
    /// Kept only from a line drawn at its own size: one first laid out in a scene still growing keeps that
    /// moment's cut of a variable font, and stood out among its neighbours for good.
    pub fn laid(&self, s: &str, format: &IDWriteTextFormat, w: f32, h: f32) -> Option<IDWriteTextLayout> {
        let mut t = windows_numerics::Matrix3x2::default();
        unsafe { self.dc.GetTransform(&mut t) };
        let plain = (t.M11, t.M12, t.M21, t.M22) == (1.0, 0.0, 0.0, 1.0);
        let key = (s.to_string(), windows::core::Interface::as_raw(format) as usize, w.to_bits(), h.to_bits());
        if let Some(l) = self.laid.borrow().get(&key).filter(|_| plain) {
            return Some(l.clone());
        }
        let units: Vec<u16> = s.encode_utf16().collect();
        let made = unsafe { self.dwrite.CreateTextLayout(&units, format, w, h) }.ok()?;
        if !plain {
            return Some(made);
        }
        let mut kept = self.laid.borrow_mut();
        // shortcut: emptied whole when a box on its way has filled it with widths; keep the last used if that shows.
        if kept.len() > 1024 {
            kept.clear();
        }
        kept.insert(key, made.clone());
        Some(made)
    }

    /// The device context itself, for the Frame shell's painter (`shell::frame::gfx`), which
    /// draws shapes and type the Kit's verbs do not have - paths, arcs, layers, effects.
    pub fn dc(&self) -> &ID2D1DeviceContext {
        &self.dc
    }

    /// The DirectWrite factory, for the Frame shell's own text formats.
    pub fn dwrite(&self) -> &IDWriteFactory {
        &self.dwrite
    }

    /// **A swap chain's back buffer, as something Direct2D can draw on.** One per frame,
    /// because a flip-model chain hands out a different buffer after every present.
    pub fn bitmap_for(
        &self,
        surface: &windows::Win32::Graphics::Dxgi::IDXGISurface,
        dpi: u32,
    ) -> Result<ID2D1Bitmap1, String> {
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi as f32,
            dpiY: dpi as f32,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        unsafe { self.dc.CreateBitmapFromDxgiSurface(surface, Some(&props)) }
            .map_err(|e| format!("CreateBitmapFromDxgiSurface failed: {e}"))
    }

    /// **One frame on one surface.** The target is bound, the DPI is declared - this is
    /// the single line that makes every number below logical - the surface is cleared to
    /// nothing, and the caller draws. Clearing to transparent rather than to a colour is
    /// what "alpha belongs to the fill" means at the bottom: a surface owns no material
    /// of its own, and what shows through where nothing was drawn is the desktop.
    pub fn frame(
        &self,
        target: &ID2D1Bitmap1,
        dpi: u32,
        draw: impl FnOnce(&Kit),
    ) -> Result<(), String> {
        self.frame_in(target, dpi, None, draw)
    }

    /// [`Kit::frame`], clearing only `stale` when given (the rectangles this buffer still holds
    /// paint in; the rest of it is already nothing), so a band's repaint costs the band.
    pub fn frame_in<R>(
        &self,
        target: &ID2D1Bitmap1,
        dpi: u32,
        stale: Option<&[crate::model::frame::Box2]>,
        draw: impl FnOnce(&Kit) -> R,
    ) -> Result<R, String> {
        use windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED;
        unsafe {
            self.dc.SetTarget(target);
            self.dc.SetDpi(dpi as f32, dpi as f32);
            self.dc.BeginDraw();
            match stale {
                None => self.dc.Clear(None),
                Some(rects) => {
                    for b in rects {
                        let r = D2D_RECT_F { left: b.l.floor(), top: b.t.floor(), right: b.r.ceil(), bottom: b.b.ceil() };
                        self.dc.PushAxisAlignedClip(&r, D2D1_ANTIALIAS_MODE_ALIASED);
                        self.dc.Clear(None);
                        self.dc.PopAxisAlignedClip();
                    }
                }
            }
            let out = draw(self);
            let end = self.dc.EndDraw(None, None);
            self.dc.SetTarget(None);
            end.map(|_| out).map_err(|e| format!("EndDraw failed: {e}"))
        }
    }

    /// **One frame drawn into memory instead of a window** - the bar's offscreen proof
    /// (`examples/bar_shots.rs`): the very same verbs on a target bitmap, read back as
    /// premultiplied BGRA rows of `w * 4` bytes. Nothing on screen is touched.
    pub fn offscreen(&self, w: u32, h: u32, draw: impl FnOnce(&Kit)) -> Result<Vec<u8>, String> {
        use windows::Win32::Graphics::Direct2D::{D2D1_BITMAP_OPTIONS_CPU_READ, D2D1_MAP_OPTIONS_READ};
        let props = |options| D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: options,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let size = D2D_SIZE_U { width: w, height: h };
        unsafe {
            let target = self
                .dc
                .CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET))
                .map_err(|e| format!("offscreen target: {e}"))?;
            let t = std::time::Instant::now();
            self.frame(&target, 96, draw)?;
            LAST_OFFSCREEN_US.store(t.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
            let read = self
                .dc
                .CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW))
                .map_err(|e| format!("offscreen readback: {e}"))?;
            read.CopyFromBitmap(None, &target, None).map_err(|e| format!("CopyFromBitmap: {e}"))?;
            let map = read.Map(D2D1_MAP_OPTIONS_READ).map_err(|e| format!("Map: {e}"))?;
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for row in 0..h as usize {
                let start = map.bits.add(row * map.pitch as usize);
                out.extend_from_slice(std::slice::from_raw_parts(start, w as usize * 4));
            }
            let _ = read.Unmap();
            Ok(out)
        }
    }

    // ---------------------------------------------------------------------------------
    // The verbs
    // ---------------------------------------------------------------------------------

    pub fn fill_rect(&self, x: f32, y: f32, w: f32, h: f32, rgb: u32, alpha: f32) {
        unsafe {
            if let Ok(brush) = self.brush(rgb, alpha) {
                self.dc.FillRectangle(&rect(x, y, w, h), &brush);
            }
        }
    }

    pub fn fill_round_rect(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        rgb: u32,
        alpha: f32,
    ) {
        unsafe {
            if let Ok(brush) = self.brush(rgb, alpha) {
                self.dc.FillRoundedRectangle(&round(x, y, w, h, radius), &brush);
            }
        }
    }

    /// **The tab strip's plank** (`spec.md` §9, ticket `look/21`): opaque, rounded on its
    /// top two corners only, square on the bottom - it stands on a column rather than
    /// hovering over it. Built from the uniform primitive above and nothing bespoke: a
    /// fully rounded rectangle, then a second, plain fill squares the bottom band back
    /// off - two draws, not a path geometry for one shape this program has exactly one
    /// user of.
    pub fn fill_top_round_rect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, rgb: u32, alpha: f32) {
        let r = radius.max(0.0).min(h).min(w / 2.0);
        self.fill_round_rect(x, y, w, h, r, rgb, alpha);
        if r > 0.0 {
            self.fill_rect(x, y + h - r, w, r, rgb, alpha);
        }
    }

    /// **A stroke straddles its rectangle**, half in and half out - so a caller who wants
    /// an edge to land somewhere exact passes the centre line, and the radius that goes
    /// with it is the centre one too.
    pub fn stroke_round_rect(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        width: f32,
        rgb: u32,
        alpha: f32,
    ) {
        unsafe {
            if let Ok(brush) = self.brush(rgb, alpha) {
                self.dc
                    .DrawRoundedRectangle(&round(x, y, w, h, radius), &brush, width, None);
            }
        }
    }

    /// One line of text in a rectangle, clipped to it and never wrapped. Every label in
    /// this program is one line in a band; a paragraph is not a thing it draws.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        s: &str,
        size: f32,
        weight: Weight,
        valign: VAlign,
        rgb: u32,
        alpha: f32,
    ) {
        self.text_opt(x, y, w, h, s, size, weight, valign, rgb, alpha, D2D1_DRAW_TEXT_OPTIONS_NONE, true);
    }

    /// **Exactly [`Kit::text`], for a glyph that is moving this frame.** DirectWrite pins
    /// a baseline to the pixel grid by default, and a baseline snapped mid-flight
    /// stutters; a stationary label wants the snap, which is why this is a second entry
    /// point rather than a flag every caller has to pass (`spec.md` §8, ticket `look/20`).
    #[allow(clippy::too_many_arguments)]
    pub fn text_moving(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        s: &str,
        size: f32,
        weight: Weight,
        valign: VAlign,
        rgb: u32,
        alpha: f32,
    ) {
        self.text_opt(x, y, w, h, s, size, weight, valign, rgb, alpha, D2D1_DRAW_TEXT_OPTIONS_NO_SNAP, false);
    }

    #[allow(clippy::too_many_arguments)]
    fn text_opt(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        s: &str,
        size: f32,
        weight: Weight,
        valign: VAlign,
        rgb: u32,
        alpha: f32,
        opts: D2D1_DRAW_TEXT_OPTIONS,
        trim: bool,
    ) {
        let Ok(format) = self.text_format(size, weight, valign, trim) else {
            return;
        };
        let Ok(brush) = self.brush(rgb, alpha) else {
            return;
        };
        let Some(line) = self.laid(s, &format, w.max(0.0), h.max(0.0)) else {
            return;
        };
        unsafe { self.dc.DrawTextLayout(windows_numerics::Vector2 { X: x, Y: y }, &line, &brush, opts) };
    }

    /// **A line's own width, unconstrained** - what `DrawTextW(DT_CALCRECT | DT_SINGLELINE)`
    /// answered before the new renderer. The bar lays itself out by it: a pill's width and
    /// a column's icon both start where the label's own measured width ends, and the
    /// picture and the hit test have to agree on that number exactly - so this shares the
    /// very same text-format cache [`Kit::text`] draws with, rather than a second answer
    /// to "how wide is this font" living beside it.
    ///
    /// **Trailing whitespace is part of the width.** DirectWrite reports the two numbers
    /// separately and `width` is the one that drops it - which is right for centring a
    /// label and wrong for everything the configurator's caret does with this: the caret
    /// sits at the end of the text before it, so a space typed at the end measured as
    /// nothing at all and the caret simply stopped moving.
    pub fn text_width(&self, s: &str, size: f32, weight: Weight) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        let key = (s.to_string(), ((size * 2.0).round() as u32) << 3 | weight as u32);
        if let Some(w) = self.widths.borrow().get(&key) {
            return *w;
        }
        let w = self.measure(s, size, weight);
        let mut cache = self.widths.borrow_mut();
        if cache.len() > 1024 {
            cache.clear();
        }
        cache.insert(key, w);
        w
    }

    fn measure(&self, s: &str, size: f32, weight: Weight) -> f32 {
        let Ok(format) = self.text_format(size, weight, VAlign::Top, false) else {
            return 0.0;
        };
        let text: Vec<u16> = s.encode_utf16().collect();
        let Ok(layout) =
            (unsafe { self.dwrite.CreateTextLayout(&text, &format, f32::MAX, f32::MAX) })
        else {
            return 0.0;
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        if unsafe { layout.GetMetrics(&mut metrics) }.is_err() {
            return 0.0;
        }
        metrics.widthIncludingTrailingWhitespace
    }

    /// **A program's icon**, drawn from raw BGRA pixels rather than through `DrawIconEx` -
    /// a composed surface has no HDC for an `HICON` to be drawn onto. The bitmap is
    /// uploaded once per `key` and kept: [`Kit::icon`] is called on every repaint of every
    /// column, and a GPU upload is not a price a bar pays on every workspace change.
    ///
    /// `size` is a square; the bitmap is stretched to it exactly as `DrawIconEx` used to
    /// stretch a large icon down to the bar's own size. The pixels are **straight** alpha
    /// (`crate::shell::icons::icon_for`'s repair leaves it that way) - Direct2D draws a
    /// straight-alpha *source* bitmap correctly onto the premultiplied target every
    /// surface here is, so nothing is premultiplied on the way in.
    pub fn icon(&self, x: f32, y: f32, size: f32, key: &str, w: i32, h: i32, bgra: &[u8]) {
        self.image([x, y, size, size], None, 1.0, key, w, h, bgra);
    }

    /// **Any picture**, the way [`Kit::icon`] draws one: uploaded once per `key`, drawn
    /// into `dest` (`[x, y, w, h]`) from `source` (bitmap pixels; `None` is all of it).
    /// A key of the form `slot@version` evicts every other version of its slot.
    pub fn image(&self, dest: [f32; 4], source: Option<[f32; 4]>, alpha: f32, key: &str, w: i32, h: i32, bgra: &[u8]) {
        if w <= 0 || h <= 0 || bgra.len() < (w as usize) * (h as usize) * 4 {
            return;
        }
        let cached = self
            .icons
            .borrow()
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, b)| b.clone());
        let bitmap = match cached {
            Some(b) => b,
            None => {
                // **Direct2D has no straight-alpha bitmap.** Premultiplied and ignore are
                // the whole of what it takes; asking for straight fails the create, and
                // the icon then goes missing without a word. An `HICON` dumped through
                // `GetDIBits` is straight, so it is multiplied through here - once per
                // icon, on the way into the cache below.
                let mut premul = bgra[..(w as usize) * (h as usize) * 4].to_vec();
                for px in premul.chunks_exact_mut(4) {
                    let a = px[3] as u32;
                    for c in &mut px[..3] {
                        *c = ((*c as u32 * a + 127) / 255) as u8;
                    }
                }
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
                    colorContext: std::mem::ManuallyDrop::new(None),
                };
                let made = unsafe {
                    self.dc.CreateBitmap(
                        D2D_SIZE_U {
                            width: w as u32,
                            height: h as u32,
                        },
                        Some(premul.as_ptr() as *const core::ffi::c_void),
                        (w as u32) * 4,
                        &props,
                    )
                };
                let Ok(b) = made else { return };
                let mut icons = self.icons.borrow_mut();
                // `slot@version`: a new version of a slot replaces the old upload, not joins it.
                if let Some((slot, _)) = key.split_once('@') {
                    icons.retain(|(k, _)| k.split_once('@').map_or(true, |(s, _)| s != slot));
                }
                icons.push((key.to_string(), b.clone()));
                b
            }
        };
        let dest = rect(dest[0], dest[1], dest[2], dest[3]);
        let source = source.map(|s| rect(s[0], s[1], s[2], s[3]));
        unsafe {
            let _ = self.dc.DrawBitmap(
                &bitmap,
                Some(&dest),
                alpha,
                D2D1_INTERPOLATION_MODE_LINEAR,
                source.as_ref().map(|r| r as *const D2D_RECT_F),
                None,
            );
        }
    }

    /// **Restrict every verb inside `draw` to one rectangle.** Axis-aligned, so it costs
    /// a push and a pop and nothing else. The bar's accent stripe is this spec's one shape
    /// that needs it: the full pill is filled again in `accent` through a two-DIP band at
    /// its bottom, so the stripe picks up exactly the pill's own corner rounding instead
    /// of carrying a second, independent one (§7).
    pub fn clip(&self, x: f32, y: f32, w: f32, h: f32, draw: impl FnOnce()) {
        unsafe {
            let clip = rect(x, y, w, h);
            let _ = self.dc.PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            draw();
            let _ = self.dc.PopAxisAlignedClip();
        }
    }

    /// **A rectangle filled with `rgb`, fading from fully transparent to fully opaque.**
    /// The one truncation mark for every cut on the bar (§7): a pill that shrank, a pill
    /// past the model's own ceiling, and the floating row's left end all draw this over
    /// their own last pixels, so the eye has no reason to tell why something was cut.
    ///
    /// `reversed` puts the opaque end at `x` instead of `x + w` - a pill's cut faces
    /// right (transparent-to-opaque, left to right) and the floating row's faces left
    /// (opaque-to-transparent), and the direction is the only thing that differs between
    /// them (ticket `look/20`).
    pub fn fade_rect(&self, x: f32, y: f32, w: f32, h: f32, rgb: u32, reversed: bool) {
        let ok = (|| -> windows::core::Result<()> {
            unsafe {
                let (near, far) = if reversed { (1.0, 0.0) } else { (0.0, 1.0) };
                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: colour(rgb, near),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: colour(rgb, far),
                    },
                ];
                let collection = self.dc.CreateGradientStopCollection(
                    &stops,
                    D2D1_COLOR_SPACE_SRGB,
                    D2D1_COLOR_SPACE_SRGB,
                    D2D1_BUFFER_PRECISION_8BPC_UNORM,
                    D2D1_EXTEND_MODE_CLAMP,
                    D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT,
                )?;
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: x, Y: y },
                    endPoint: Vector2 { X: x + w, Y: y },
                };
                let brush = self.dc.CreateLinearGradientBrush(&props, None, &collection)?;
                self.dc.FillRectangle(&rect(x, y, w, h), &brush);
                Ok(())
            }
        })();
        let _ = ok;
    }

    /// **The soft edge under a card, and the one place pixels are spoken here.** The
    /// silhouette is rendered into a bitmap of its own, and a bitmap has a resolution:
    /// its size is asked for twice, once in DIP so the drawing inside it lands where the
    /// caller meant, and once in **pixels** so it is not two-thirds of a card at 150 %.
    ///
    /// The blur runs over the silhouette's alpha, so the shape is filled with anything
    /// opaque and the colour comes from the effect.
    #[allow(clippy::too_many_arguments)]
    pub fn shadow(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        blur: f32,
        offset: (f32, f32),
        rgb: u32,
        alpha: f32,
    ) {
        let ok = (|| -> windows::core::Result<()> {
            unsafe {
                let mut dpi = (0f32, 0f32);
                self.dc.GetDpi(&mut dpi.0, &mut dpi.1);
                let px = |dip: f32, d: f32| (dip * d / 96.0).ceil().max(1.0) as u32;
                let mask = self.dc.CreateCompatibleRenderTarget(
                    Some(&D2D_SIZE_F {
                        width: w,
                        height: h,
                    }),
                    Some(&D2D_SIZE_U {
                        width: px(w, dpi.0),
                        height: px(h, dpi.1),
                    }),
                    None,
                    D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
                )?;
                let ink = mask.CreateSolidColorBrush(&colour(0xFFFFFF, 1.0), None)?;
                mask.BeginDraw();
                mask.Clear(None);
                mask.FillRoundedRectangle(&round(0.0, 0.0, w, h, radius), &ink);
                mask.EndDraw(None, None)?;

                let effect = self.dc.CreateEffect(&CLSID_D2D1Shadow)?;
                effect.SetInput(0, &mask.GetBitmap()?, true);
                effect.SetValue(
                    D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
                    D2D1_PROPERTY_TYPE_FLOAT,
                    &blur.to_le_bytes(),
                )?;
                let c = colour(rgb, alpha);
                effect.SetValue(
                    D2D1_SHADOW_PROP_COLOR.0 as u32,
                    D2D1_PROPERTY_TYPE_VECTOR4,
                    std::slice::from_raw_parts(
                        &c as *const D2D1_COLOR_F as *const u8,
                        std::mem::size_of::<D2D1_COLOR_F>(),
                    ),
                )?;
                self.dc.DrawImage(
                    &effect.GetOutput()?,
                    Some(&Vector2 {
                        X: x + offset.0,
                        Y: y + offset.1,
                    }),
                    None,
                    D2D1_INTERPOLATION_MODE_LINEAR,
                    D2D1_COMPOSITE_MODE_SOURCE_OVER,
                );
                Ok(())
            }
        })();
        let _ = ok;
    }

    // ---------------------------------------------------------------------------------
    // What the verbs are made of
    // ---------------------------------------------------------------------------------

    /// A solid brush, per call. It holds no GPU resource - the cache the spike suggested
    /// is for text layouts, and the spec says out loud that the caches are guidance and
    /// not conditions.
    fn brush(
        &self,
        rgb: u32,
        alpha: f32,
    ) -> windows::core::Result<windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush> {
        unsafe { self.dc.CreateSolidColorBrush(&colour(rgb, alpha), None) }
    }

    fn text_format(
        &self,
        size: f32,
        weight: Weight,
        valign: VAlign,
        trim: bool,
    ) -> windows::core::Result<IDWriteTextFormat> {
        // Half-DIP resolution on the key, because the type scale has a 13.5 in it. The
        // weight, the vertical alignment and the trimming ride in the same key: all three
        // are baked into the format object, so two of them that disagree are two formats.
        let key = ((size * 2.0).round() as u32) << 6
            | ((weight == Weight::Mono) as u32) << 5
            | ((weight == Weight::MonoBold) as u32) << 4
            | ((weight == Weight::Icon) as u32) << 3
            | ((weight == Weight::SemiBold) as u32) << 2
            | ((valign == VAlign::Middle) as u32) << 1
            | trim as u32;
        let middle = valign == VAlign::Middle;
        if let Some((_, f)) = self.formats.borrow().iter().find(|(k, _)| *k == key) {
            return Ok(f.clone());
        }
        let icon_family = windows::core::HSTRING::from(crate::shell::icon_font::family());
        let family = match weight {
            Weight::Icon if !icon_family.is_empty() => PCWSTR(icon_family.as_ptr()),
            Weight::Mono | Weight::MonoBold => MONO,
            _ => FAMILY,
        };
        let format = unsafe {
            self.dwrite.CreateTextFormat(
                family,
                None,
                match weight {
                    Weight::SemiBold | Weight::MonoBold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    _ => DWRITE_FONT_WEIGHT_NORMAL,
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                windows::core::w!(""),
            )?
        };
        unsafe {
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            format.SetParagraphAlignment(match middle {
                true => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                false => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
            })?;
            // **A line never leaves the box it was given.** DirectWrite does not clip to
            // the layout rectangle on its own, so without this a path, a rule name or a
            // note simply painted on over its neighbour and out past the window edge.
            // An ellipsis rather than a hard cut, because the cut character is what tells
            // the reader there is more. `text_moving` opts out: a pill's label is drawn
            // in a deliberately too-small box while its width is still travelling
            // (`bar.rs`), and trimming that would flash an ellipsis through every
            // animation.
            if trim {
                let sign = self.dwrite.CreateEllipsisTrimmingSign(&format)?;
                let opts = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                format.SetTrimming(&opts, &sign)?;
            }
        }
        self.formats.borrow_mut().push((key, format.clone()));
        Ok(format)
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

fn round(x: f32, y: f32, w: f32, h: f32, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: rect(x, y, w, h),
        radiusX: radius,
        radiusY: radius,
    }
}

/// `0xRRGGBB` plus an alpha, in the four floats Direct2D wants. Straight division: the
/// swap chain's format is `B8G8R8A8_UNORM` and not its `_SRGB` twin, so there is no
/// conversion to do and none is invented.
fn colour(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a: alpha,
    }
}
