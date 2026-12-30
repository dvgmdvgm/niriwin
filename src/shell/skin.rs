//! **The skins' painter** (ADR 0019). A skinned frame is two passes on the one device: Direct2D
//! writes the widgets and the drawers, *without* their bands, fills and bodies, into a texture of the
//! monitor's size ([`content`]); then a pixel shader makes the matter - from the same rectangles the
//! painters laid out and the hit test answers by - and lays that writing on it ([`compose`]).
//! The shader is `src/shell/skins/matter.hlsl`, compiled by `build.rs` once for each material.
//!
//! The painters stay one: where a painter would fill the active pill it asks [`mark`], which on a
//! skinned frame keeps the rectangle for the shader and answers "done". Outside of a skinned frame
//! ([`drawing`] is `None`) nothing here is reached: the configurator's mock and every golden draw the
//! plain shell, in the skin's colours.
//!
//! **What glass sees** is [`Desk`]: the wallpaper under the bands, where no window stands, and a
//! picture of the screen under a panel, taken the moment before it comes out and kept up with what moves
//! there ([`see`], [`crate::shell::behind`]). Both are kept sharp at half
//! the size with their mips, and small and out of focus, made on the card when they change: the shader
//! takes the sharp one through the rim, which is a lens, and the soft one through the middle.
//!
//! The focus ring is a tube of the same glass ([`ring`]), on a surface of its own.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use windows::core::Interface;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1;
use windows::Win32::Graphics::Direct3D::{D3D11_SRV_DIMENSION_TEXTURE2D, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::Win32::Foundation::RECT;

use crate::model::bar_style::Colours;
use crate::model::frame::Box2;
use crate::model::ids::MonitorId;
use crate::model::skin::{Life, Skin};
use crate::shell::gpu::Gpu;
use crate::shell::paint::Kit;

macro_rules! cso {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))
    };
}

// ------------------------------------------------------------------------------ what the painters ask

thread_local! {
    static DRAWING: Cell<Option<(Skin, Colours)>> = const { Cell::new(None) };
    static SHADED: Cell<bool> = const { Cell::new(false) };
    static MARKS: RefCell<Vec<Box2>> = const { RefCell::new(Vec::new()) };
    static PAINTER: RefCell<Option<Painter>> = const { RefCell::new(None) };
}

/// The skin whose writing is being drawn on this thread now, and its colours.
pub fn drawing() -> Option<(Skin, Colours)> {
    DRAWING.with(Cell::get)
}

/// Whether the matter of that frame is the shader's. If not, its bodies are [`crate::shell::dress`]'s: a
/// shell of its own, and any shell in the configurator's picture.
pub fn shaded() -> bool {
    SHADED.with(Cell::get)
}

/// Run `f` as a skinned frame whose bodies are drawn as they come.
pub fn dressed<R>(skin: Skin, colours: Colours, f: impl FnOnce() -> R) -> R {
    DRAWING.with(|d| d.set(Some((skin, colours))));
    let out = f();
    DRAWING.with(|d| d.set(None));
    out
}

/// Run `f` as a skinned frame; the rectangles left to the shader come back with its answer.
pub fn with_skin<R>(skin: Skin, colours: Colours, f: impl FnOnce() -> R) -> (R, Vec<Box2>) {
    SHADED.with(|d| d.set(true));
    DRAWING.with(|d| d.set(Some((skin, colours))));
    MARKS.with(|m| m.borrow_mut().clear());
    let out = f();
    DRAWING.with(|d| d.set(None));
    SHADED.with(|d| d.set(false));
    (out, MARKS.with(|m| std::mem::take(&mut *m.borrow_mut())))
}

/// The active workspace's pill. `true`: a skinned frame is being drawn, and its pill is made
/// (`kit`'s own coordinates).
pub fn mark(kit: &Kit, x: f32, y: f32, w: f32, h: f32) -> bool {
    if drawing().is_none() {
        return false;
    }
    if !shaded() {
        crate::shell::dress::chosen_on_edge(kit, Box2::new(x, y, x + w, y + h));
        return true;
    }
    let mut t = windows_numerics::Matrix3x2::default();
    unsafe { kit.dc().GetTransform(&mut t) };
    MARKS.with(|m| m.borrow_mut().push(Box2::new(x + t.M31, y + t.M32, x + w + t.M31, y + h + t.M32)));
    true
}

// ------------------------------------------------------------------------------ the frame's facts

const CAPS: usize = 16;
const PANELS: usize = 8;

/// `cbuffer Frame` of `matter.hlsl`, field for field.
#[repr(C)]
#[derive(Clone, Copy)]
struct Frame {
    size: [f32; 2],
    s: f32,
    born: f32,
    band: [f32; 4],
    bg: [f32; 3],
    n_caps: f32,
    fg: [f32; 3],
    n_marks: f32,
    accent: [f32; 3],
    n_panels: f32,
    caps: [[f32; 4]; CAPS],
    marks: [[f32; 4]; CAPS],
    panels: [[f32; 4]; PANELS],
    panel_info: [[f32; 4]; PANELS],
    panel_src: [[f32; 4]; PANELS],
    figures: [f32; 4],
    paper: [f32; 4],
}

/// `cbuffer Soften` of `matter.hlsl`.
#[repr(C)]
struct Soften {
    from: [f32; 4],
    step: [f32; 4],
}

/// `cbuffer Ring` of `matter.hlsl`, field for field.
#[repr(C)]
struct RingFacts {
    hole: [f32; 4],
    at: [f32; 2],
    screen: [f32; 2],
    tint: [f32; 3],
    wide: f32,
    radius: f32,
    unit: f32,
    came: f32,
    shown: f32,
    wall: f32,
    lap: f32,
    none: [f32; 2],
}

/// Which picture of a monitor: the shell over its windows, or the empty desk's under them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layer {
    Over,
    Under,
}

/// A drawer that is out: where it rests, out of which side (`SIDES` order), what it grew from, how
/// far out it is across its edge and - a little behind - away from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Out {
    pub kind: crate::model::drawers::Kind,
    pub rest: Box2,
    pub from: Box2,
    pub side: usize,
    pub wide: f32,
    pub deep: f32,
    /// Its corners' radius at rest, device px.
    pub round: f32,
}

impl Out {
    /// Its body now: between what it grew from and where it rests, overshooting on the spring.
    pub fn body(&self) -> Box2 {
        let (x, y) = if self.side == 0 || self.side == 3 { (self.wide, self.deep) } else { (self.deep, self.wide) };
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let (f, r) = (&self.from, &self.rest);
        Box2::new(mix(f.l, r.l, x), mix(f.t, r.t, y), mix(f.r, r.r, x), mix(f.b, r.b, y))
    }
}

/// Everything one skinned frame is made from.
pub struct Scene<'a> {
    pub skin: Skin,
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    /// Each edge's thickness, device px, in `SIDES` order (top, left, right, bottom); 0 is off.
    pub band: [f32; 4],
    pub colours: Colours,
    pub life: &'a Life,
    pub now: f64,
    /// A capsule to each zone of an edge that holds something.
    pub caps: Vec<Box2>,
    pub marks: Vec<Box2>,
    pub outs: Vec<Out>,
    /// Where figures of glass are written, which (the same number, the same shapes), and how much of them has come.
    pub figures: Option<(Box2, u32, f32)>,
}

fn rgb(c: u32) -> [f32; 3] {
    [((c >> 16) & 0xFF) as f32 / 255.0, ((c >> 8) & 0xFF) as f32 / 255.0, (c & 0xFF) as f32 / 255.0]
}

fn four(b: &Box2) -> [f32; 4] {
    [b.l, b.t, b.r, b.b]
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How far the matter reaches past a band and a body, logical px: its shadow.
const REACH: f32 = 44.0;

impl Scene<'_> {
    /// Every rectangle something is painted in, where the pixel shader runs.
    pub fn area(&self) -> Vec<Box2> {
        let (w, h, r) = (self.w, self.h, REACH * self.scale);
        let screen = Box2::new(0.0, 0.0, w, h);
        let b = self.band;
        let edges = [Box2::new(0.0, 0.0, w, b[0] + r), Box2::new(0.0, 0.0, b[1] + r, h), Box2::new(w - b[2] - r, 0.0, w, h), Box2::new(0.0, h - b[3] - r, w, h)];
        let on = edges.into_iter().zip(b).filter(|(_, t)| *t > 0.5).map(|(e, _)| e);
        on.chain(self.outs.iter().map(|o| o.body().grow(r))).chain(self.figures.map(|f| f.0)).map(|x| x.intersect(&screen)).filter(|x| !x.is_empty()).collect()
    }

    fn frame(&self, paper: (u32, u32), relief: f32) -> Frame {
        let mut f = Frame {
            size: [self.w, self.h],
            s: self.scale,
            born: self.life.born(self.now),
            band: self.band,
            bg: rgb(self.colours.background),
            n_caps: self.caps.len().min(CAPS) as f32,
            fg: rgb(self.colours.foreground),
            n_marks: self.marks.len().min(CAPS) as f32,
            accent: rgb(self.colours.accent),
            n_panels: self.outs.len().min(PANELS) as f32,
            caps: [[0.0; 4]; CAPS],
            marks: [[0.0; 4]; CAPS],
            panels: [[0.0; 4]; PANELS],
            panel_info: [[0.0; 4]; PANELS],
            panel_src: [[0.0; 4]; PANELS],
            figures: self.figures.as_ref().map_or([0.0; 4], |f| four(&f.0)),
            paper: [paper.0 as f32, paper.1 as f32, self.figures.map_or(0.0, |f| f.2), 1.0 / relief],
        };
        f.caps.iter_mut().zip(&self.caps).for_each(|(to, b)| *to = four(b));
        f.marks.iter_mut().zip(&self.marks).for_each(|(to, b)| *to = four(b));
        for (i, o) in self.outs.iter().take(PANELS).enumerate() {
            let body = o.body();
            let t = o.deep.clamp(0.0, 1.0);
            // Out of nothing it is a drop, as round as it can be.
            let small = if o.from.is_empty() { body.w().min(body.h()) } else { o.from.w().min(o.from.h()) } / 2.0;
            // The writing hangs from the middle of its edge and comes up to size with the body.
            let scale = 0.92 + 0.08 * o.deep.min(1.0);
            let hinge = |b: &Box2| [((b.l + b.r) / 2.0, b.t), (b.l, (b.t + b.b) / 2.0), (b.r, (b.t + b.b) / 2.0), ((b.l + b.r) / 2.0, b.b)][o.side];
            let (rest, now) = (hinge(&o.rest), hinge(&body));
            f.panels[i] = four(&body);
            f.panel_info[i] = [small + (o.round - small) * t, smooth(0.4, 0.92, o.deep), o.side as f32, 1.0 - smooth(0.55, 0.95, o.deep)];
            f.panel_src[i] = [rest.0 - (now.0 - body.l) / scale, rest.1 - (now.1 - body.t) / scale, scale, 0.0];
        }
        f
    }
}

// ------------------------------------------------------------------------------ the device objects

struct Content {
    bitmap: ID2D1Bitmap1,
    view: ID3D11ShaderResourceView,
    size: (u32, u32),
    /// The monitor it was written for.
    of: (u32, u32),
}

struct Painter {
    cx: ID3D11DeviceContext,
    vs_full: ID3D11VertexShader,
    ps_clear: ID3D11PixelShader,
    ps_glass: ID3D11PixelShader,
    ps_soften: ID3D11PixelShader,
    ps_ring: ID3D11PixelShader,
    ps_pane: ID3D11PixelShader,
    /// What is premultiplied, over what is there.
    over: Option<ID3D11BlendState>,
    /// `Frame`, `Soften`, `Ring`: registers 0 to 2.
    facts: [Option<ID3D11Buffer>; 3],
    /// As it is, and for what is squeezed one way only.
    samplers: [Option<ID3D11SamplerState>; 2],
    raster: ID3D11RasterizerState,
    contents: HashMap<(MonitorId, Layer), Content>,
    desks: HashMap<MonitorId, Desk>,
    /// The figures' relief: its size, which figures, how much of them had come.
    reliefs: HashMap<MonitorId, ((u32, u32), u32, f32, ID3D11ShaderResourceView)>,
}

impl Painter {
    fn new(device: &ID3D11Device) -> windows::core::Result<Painter> {
        unsafe {
            let ps = |code: &[u8]| -> windows::core::Result<ID3D11PixelShader> {
                let mut p = None;
                device.CreatePixelShader(code, None, Some(&mut p))?;
                p.ok_or_else(windows::core::Error::empty)
            };
            let mut vs_full = None;
            device.CreateVertexShader(cso!("vs_full"), None, Some(&mut vs_full))?;
            let facts = |size: usize| -> windows::core::Result<Option<ID3D11Buffer>> {
                let desc = D3D11_BUFFER_DESC { ByteWidth: size as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
                let mut b = None;
                device.CreateBuffer(&desc, None, Some(&mut b))?;
                Ok(b)
            };
            let sampler = |filter| -> windows::core::Result<Option<ID3D11SamplerState>> {
                let desc = D3D11_SAMPLER_DESC {
                    Filter: filter,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    MaxAnisotropy: 8,
                    MaxLOD: D3D11_FLOAT32_MAX,
                    ..Default::default()
                };
                let mut s = None;
                device.CreateSamplerState(&desc, Some(&mut s))?;
                Ok(s)
            };
            let mut raster = None;
            let desc = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: true.into(), DepthClipEnable: true.into(), ..Default::default() };
            device.CreateRasterizerState(&desc, Some(&mut raster))?;
            let mut blend = D3D11_BLEND_DESC::default();
            blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut over = None;
            device.CreateBlendState(&blend, Some(&mut over))?;
            let got = "the device made it";
            Ok(Painter {
                cx: device.GetImmediateContext()?,
                vs_full: vs_full.expect(got),
                ps_clear: ps(cso!("ps_clear"))?,
                ps_glass: ps(cso!("ps_glass"))?,
                ps_soften: ps(cso!("ps_soften"))?,
                ps_ring: ps(cso!("ps_ring"))?,
                ps_pane: ps(cso!("ps_pane"))?,
                over,
                facts: [facts(std::mem::size_of::<Frame>())?, facts(std::mem::size_of::<Soften>())?, facts(std::mem::size_of::<RingFacts>())?],
                samplers: [sampler(D3D11_FILTER_MIN_MAG_MIP_LINEAR)?, sampler(D3D11_FILTER_ANISOTROPIC)?],
                raster: raster.expect(got),
                contents: HashMap::new(),
                desks: HashMap::new(),
                reliefs: HashMap::new(),
            })
        }
    }
}

// ------------------------------------------------------------------------------ what glass sees

/// How much smaller a blurred picture is kept than the monitor: it needs no more.
const SHRINK: u32 = 4;
/// How much smaller the desk is kept for the glass, whose rim shows it sharp.
const CELL: u32 = 2;
/// How much smaller it is out of focus, and how far out, logical px.
const HAZE: u32 = 12;
const HAZE_BY: f32 = 26.0;
/// The bell of `ps_soften`, in its taps.
const BELL: f32 = 4.26;

/// **The desktop under one monitor's shell**, at half its size with its mips, and small and out of focus.
struct Desk {
    size: (u32, u32),
    /// The key of the wallpaper's picture.
    key: Option<String>,
    /// The wallpaper: what the bands and the empty desk's glass lie over.
    wall: Seen,
    /// The same with the screen where a panel came out over it; there while one is out, or a window is
    /// under a band.
    screen: Option<Seen>,
    /// The windows last laid on it and where; `None`: it is as the screen was taken.
    laid: Option<Vec<(isize, i32, i32)>>,
    /// Windows are laid on it as they move ([`see`]).
    watched: bool,
}

struct Seen {
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    soft: ID3D11ShaderResourceView,
    /// The two textures `soft` is made on, kept for a picture that is made again.
    haze: Option<[ID3D11Texture2D; 2]>,
}

impl Seen {
    fn new(device: &ID3D11Device, (w, h): (u32, u32)) -> windows::core::Result<Seen> {
        let texture = texture(device, w, h, SEEN_AND_DRAWN, true, COLOUR)?;
        let view = view(device, &texture)?;
        Ok(Seen { soft: view.clone(), view, texture, haze: None })
    }
}

const COLOUR: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;
const SEEN_AND_DRAWN: u32 = (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32;

impl Painter {
    /// **`source`'s rectangle `at` (0 to 1) out of focus**, `w` x `h` of `format`: one way, then the other.
    /// `sigma` in pixels of the result; `mip` of the source; `figures`: how much of a point they cover.
    #[allow(clippy::too_many_arguments)]
    fn soften(&self, device: &ID3D11Device, source: &ID3D11ShaderResourceView, at: Box2, (w, h): (u32, u32), format: DXGI_FORMAT, sigma: f32, mip: f32, figures: bool) -> windows::core::Result<ID3D11ShaderResourceView> {
        let on = [texture(device, w, h, SEEN_AND_DRAWN, false, format)?, texture(device, w, h, SEEN_AND_DRAWN, false, format)?];
        self.soften_on(device, source, at, (w, h), &on, sigma, mip, figures)?;
        view(device, &on[1])
    }

    /// [`Painter::soften`] on two textures of `w` x `h`, the answer on the second.
    #[allow(clippy::too_many_arguments)]
    fn soften_on(&self, device: &ID3D11Device, source: &ID3D11ShaderResourceView, at: Box2, (w, h): (u32, u32), [across, down]: &[ID3D11Texture2D; 2], sigma: f32, mip: f32, figures: bool) -> windows::core::Result<()> {
        let (px, all) = ([1.0 / w as f32, 1.0 / h as f32], Box2::new(0.0, 0.0, w as f32, h as f32));
        let first = view(device, across)?;
        let step = sigma / BELL;
        self.pass(device, across, &all, [Some(source.clone()), None, None, None], &self.ps_soften, 1, &Soften { from: [at.l, at.t, at.w() * px[0], at.h() * px[1]], step: [at.w() * px[0] * step, 0.0, mip, figures as u8 as f32] }, &[all])?;
        self.pass(device, down, &all, [Some(first), None, None, None], &self.ps_soften, 1, &Soften { from: [0.0, 0.0, px[0], px[1]], step: [0.0, px[1] * step, 0.0, 0.0] }, &[all])
    }

    /// `seen` was drawn on: its mips and what of it is out of focus are made again.
    fn settle(&self, device: &ID3D11Device, seen: &mut Seen, monitor: (u32, u32), scale: f32) -> windows::core::Result<()> {
        unsafe { self.cx.GenerateMips(&seen.view) };
        let size = ((monitor.0 / HAZE).max(1), (monitor.1 / HAZE).max(1));
        // Read off the mip nearest to a pixel of the result.
        let mip = (HAZE as f32 / CELL as f32).log2().floor();
        if seen.haze.is_none() {
            let new = || texture(device, size.0, size.1, SEEN_AND_DRAWN, false, DXGI_FORMAT_R10G10B10A2_UNORM);
            let on = [new()?, new()?];
            seen.soft = view(device, &on[1])?;
            seen.haze = Some(on);
        }
        let Some(on) = &seen.haze else { return Ok(()) };
        self.soften_on(device, &seen.view, Box2::new(0.0, 0.0, 1.0, 1.0), size, on, HAZE_BY * scale / HAZE as f32, mip, false)
    }

    /// `on` of `target`, a surface of `all`, is emptied.
    fn clear(&self, device: &ID3D11Device, target: &ID3D11Texture2D, all: &Box2, on: &[Box2]) -> windows::core::Result<()> {
        self.pass(device, target, all, [None, None, None, None], &self.ps_clear, 1, &Soften { from: [0.0; 4], step: [0.0; 4] }, on)
    }

    /// **One pass of `ps`** over the rectangles `on` of `target`, a surface of `all`; its facts in register `slot`.
    /// Without blending: each pixel is written once, whole, however the rectangles overlap.
    #[allow(clippy::too_many_arguments)]
    fn pass<T>(&self, device: &ID3D11Device, target: &ID3D11Texture2D, all: &Box2, seen: [Option<ID3D11ShaderResourceView>; 4], ps: &ID3D11PixelShader, slot: usize, facts: &T, on: &[Box2]) -> windows::core::Result<()> {
        self.pass_over(device, target, all, seen, ps, slot, facts, on, None)
    }

    /// [`Painter::pass`] with what it writes laid on what is there by `blend`.
    #[allow(clippy::too_many_arguments)]
    fn pass_over<T>(&self, device: &ID3D11Device, target: &ID3D11Texture2D, all: &Box2, seen: [Option<ID3D11ShaderResourceView>; 4], ps: &ID3D11PixelShader, slot: usize, facts: &T, on: &[Box2], blend: Option<&ID3D11BlendState>) -> windows::core::Result<()> {
        let cx = &self.cx;
        unsafe {
            let mut rtv = None;
            device.CreateRenderTargetView(target, None, Some(&mut rtv))?;
            if let Some(b) = &self.facts[slot] {
                cx.UpdateSubresource(b, 0, None, (facts as *const T).cast(), 0, 0);
            }
            // What was drawn on may be what is read now.
            cx.OMSetRenderTargets(None, None);
            cx.PSSetShaderResources(0, Some(&seen));
            cx.OMSetRenderTargets(Some(std::slice::from_ref(&rtv)), None);
            cx.OMSetBlendState(blend, None, u32::MAX);
            cx.OMSetDepthStencilState(None, 0);
            cx.RSSetState(&self.raster);
            cx.RSSetViewports(Some(&[D3D11_VIEWPORT { TopLeftX: 0.0, TopLeftY: 0.0, Width: all.w(), Height: all.h(), MinDepth: 0.0, MaxDepth: 1.0 }]));
            cx.IASetInputLayout(None);
            cx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            cx.GSSetShader(None, None);
            cx.VSSetShader(&self.vs_full, None);
            cx.PSSetConstantBuffers(0, Some(&self.facts));
            cx.PSSetSamplers(0, Some(&self.samplers));
            cx.PSSetShader(ps, None);
            for b in on {
                let b = b.intersect(all);
                cx.RSSetScissorRects(Some(&[RECT { left: b.l.floor() as i32, top: b.t.floor() as i32, right: b.r.ceil() as i32, bottom: b.b.ceil() as i32 }]));
                cx.Draw(3, 0);
            }
            // Direct2D may not draw on what a shader is still bound to.
            cx.PSSetShaderResources(0, Some(&[None, None, None, None]));
            cx.OMSetRenderTargets(None, None);
        }
        Ok(())
    }
}

/// A picture handed in for the screen's (the offscreen shots): full size, BGRA.
static SCREEN: std::sync::Mutex<Option<std::sync::Arc<Vec<u8>>>> = std::sync::Mutex::new(None);

pub fn fix_screen(px: Option<std::sync::Arc<Vec<u8>>>) {
    *SCREEN.lock().unwrap_or_else(|e| e.into_inner()) = px;
}

/// The blur's box radius on the desk, for a monitor of this scale.
fn blur_radius(scale: f32) -> usize {
    (8.5 * scale).round().max(1.0) as usize
}

impl Painter {
    /// `monitor`'s desk of a `w` x `h` monitor, its wallpaper as overview keeps it.
    fn desk(&mut self, device: &ID3D11Device, monitor: MonitorId, (w, h): (u32, u32), scale: f32) -> windows::core::Result<()> {
        let size = ((w / CELL).max(1), (h / CELL).max(1));
        let picture = crate::shell::overview_ui::wallpaper();
        let key = picture.as_ref().map(|p| p.0.clone());
        if self.desks.get(&monitor).is_some_and(|d| d.size == size && d.key == key) {
            return Ok(());
        }
        let px = match &picture {
            Some((_, pw, ph, px)) => covered(*pw, *ph, px, size.0, size.1),
            // A plain desktop: a quiet grey, and glass over it is quiet too.
            None => [0x34, 0x30, 0x2E, 0xFF].repeat((size.0 * size.1) as usize),
        };
        let mut wall = Seen::new(device, size)?;
        unsafe { self.cx.UpdateSubresource(&wall.texture, 0, None, px.as_ptr().cast(), size.0 * 4, 0) };
        self.settle(device, &mut wall, (w, h), scale)?;
        self.desks.insert(monitor, Desk { size, key, wall, screen: None, laid: None, watched: false });
        Ok(())
    }
}

/// **A panel is about to come out over `at`** (`monitor`'s px, its corner at `origin` on the screen):
/// what stands there now is what its glass shows until [`see`] has what moves there, and where it has nothing.
pub fn look_under(gpu: &Gpu, monitor: MonitorId, (w, h): (u32, u32), scale: f32, origin: (i32, i32), at: Box2) {
    let _ = with_painter(gpu, |p| {
        p.desk(gpu.device(), monitor, (w, h), scale).map_err(|e| e.to_string())?;
        let desk = p.desks.get_mut(&monitor).expect("just made");
        let at = at.intersect(&Box2::new(0.0, 0.0, w as f32, h as f32));
        let k = CELL as f32;
        let (x0, y0) = ((at.l / k).floor() as u32, (at.t / k).floor() as u32);
        let (cw, ch) = (((at.r / k).ceil() as u32).min(desk.size.0).saturating_sub(x0), ((at.b / k).ceil() as u32).min(desk.size.1).saturating_sub(y0));
        if cw < 2 || ch < 2 {
            return Ok(());
        }
        let Some(px) = seen((w, h), origin, (x0, y0, cw, ch), CELL) else { return Ok(()) };
        let region = D3D11_BOX { left: x0, top: y0, front: 0, right: x0 + cw, bottom: y0 + ch, back: 1 };
        if desk.screen.is_none() {
            let new = Seen::new(gpu.device(), desk.size).map_err(|e| e.to_string())?;
            unsafe { p.cx.CopyResource(&new.texture, &desk.wall.texture) };
            desk.screen = Some(new);
        }
        let Some(mut to) = desk.screen.take() else { return Ok(()) };
        unsafe { p.cx.UpdateSubresource(&to.texture, 0, Some(&region), px.as_ptr().cast(), cw * 4, 0) };
        p.settle(gpu.device(), &mut to, (w, h), scale).map_err(|e| e.to_string())?;
        if let Some(desk) = p.desks.get_mut(&monitor) {
            (desk.screen, desk.laid) = (Some(to), None);
        }
        Ok(())
    });
}

/// **The windows under `glass` as they are now**, bottom first (`monitor`'s px): laid on the picture that glass
/// is made from, there and nowhere else. `None`: none is watched any more.
pub fn see(gpu: &Gpu, monitor: MonitorId, (w, h): (u32, u32), scale: f32, glass: &[Box2], panes: Option<&[crate::shell::behind::Pane]>) -> Result<(), String> {
    let device = gpu.device();
    let said = |e: windows::core::Error| format!("skin: behind: {e}");
    with_painter(gpu, |p| {
        p.desk(device, monitor, (w, h), scale).map_err(said)?;
        let desk = p.desks.get_mut(&monitor).expect("just made");
        let Some(panes) = panes else {
            desk.watched = false;
            return Ok(());
        };
        desk.watched = true;
        if panes.is_empty() && desk.laid.as_ref().is_none_or(Vec::is_empty) {
            // Nothing came yet: the screen as it was taken stands.
            return Ok(());
        }
        let k = CELL as f32;
        let (cw, ch) = desk.size;
        let cells: Vec<Box2> = glass
            .iter()
            .map(|b| Box2::new((b.l / k).floor().max(0.0), (b.t / k).floor().max(0.0), (b.r / k).ceil().min(cw as f32), (b.b / k).ceil().min(ch as f32)))
            .filter(|b| !b.is_empty())
            .collect();
        let laid: Vec<(isize, i32, i32)> = panes.iter().map(|x| (x.key, x.at.0 as i32, x.at.1 as i32)).collect();
        // A window went or moved: under it is the wallpaper, not the picture it left behind.
        let moved = desk.laid.as_ref().is_some_and(|was| *was != laid);
        let fresh = desk.screen.is_none();
        let mut to = match desk.screen.take() {
            Some(to) => to,
            None => Seen::new(device, desk.size).map_err(said)?,
        };
        desk.laid = Some(laid);
        let wall = desk.wall.texture.clone();
        unsafe {
            if fresh {
                p.cx.CopyResource(&to.texture, &wall);
            } else if moved {
                for b in &cells {
                    let from = D3D11_BOX { left: b.l as u32, top: b.t as u32, front: 0, right: b.r as u32, bottom: b.b as u32, back: 1 };
                    p.cx.CopySubresourceRegion(&to.texture, 0, from.left, from.top, 0, &wall, 0, Some(&from));
                }
            }
        }
        let all = Box2::new(0.0, 0.0, cw as f32, ch as f32);
        for x in panes {
            let mut d = D3D11_TEXTURE2D_DESC::default();
            unsafe { x.texture.GetDesc(&mut d) };
            let (tw, th) = (d.Width as f32, d.Height as f32);
            let at = Box2::new(x.at.0 / k, x.at.1 / k, (x.at.0 + tw) / k, (x.at.1 + th) / k);
            let on: Vec<Box2> = cells.iter().map(|b| b.intersect(&at)).filter(|b| !b.is_empty()).collect();
            if on.is_empty() {
                continue;
            }
            let facts = Soften { from: [-x.at.0 / tw, -x.at.1 / th, k / tw, k / th], step: [x.alpha, 0.0, 0.0, 0.0] };
            let seen = view(device, &x.texture).map_err(said)?;
            p.pass_over(device, &to.texture, &all, [Some(seen), None, None, None], &p.ps_pane, 1, &facts, &on, p.over.as_ref()).map_err(said)?;
        }
        p.settle(device, &mut to, (w, h), scale).map_err(said)?;
        if let Some(desk) = p.desks.get_mut(&monitor) {
            desk.screen = Some(to);
        }
        Ok(())
    })
}

/// The wallpaper of a `w` x `h` monitor as the desktop shows it, small and blurred.
pub fn wall_small(w: u32, h: u32, scale: f32) -> crate::shell::frame::look::Small {
    let (sw, sh) = ((w / SHRINK).max(1), (h / SHRINK).max(1));
    let mut px = match crate::shell::overview_ui::wallpaper() {
        Some((_, pw, ph, px)) => covered(pw, ph, &px, sw, sh),
        None => [0x34, 0x30, 0x2E, 0xFF].repeat((sw * sh) as usize),
    };
    blur(&mut px, sw as usize, sh as usize, blur_radius(scale));
    crate::shell::frame::look::Small { at: Box2::new(0.0, 0.0, w as f32, h as f32), w: sw, h: sh, px: px.into(), key: String::new() }
}

/// The screen under `at` (px of a `w` x `h` monitor whose corner is `origin`), small and blurred.
pub fn screen_small((w, h): (u32, u32), scale: f32, origin: (i32, i32), at: Box2) -> Option<crate::shell::frame::look::Small> {
    let k = SHRINK as f32;
    let (x0, y0) = ((at.l / k).floor() as u32, (at.t / k).floor() as u32);
    let (cw, ch) = (((at.r / k).ceil() as u32).min(w / SHRINK).saturating_sub(x0), ((at.b / k).ceil() as u32).min(h / SHRINK).saturating_sub(y0));
    if cw < 4 || ch < 4 {
        return None;
    }
    let mut px = seen((w, h), origin, (x0, y0, cw, ch), SHRINK)?;
    // The screen's copy carries no alpha.
    px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    blur(&mut px, cw as usize, ch as usize, blur_radius(scale));
    let at = Box2::new(x0 as f32 * k, y0 as f32 * k, (x0 + cw) as f32 * k, (y0 + ch) as f32 * k);
    Some(crate::shell::frame::look::Small { at, w: cw, h: ch, px: px.into(), key: String::new() })
}

/// The screen under a rectangle of cells, each `cell` px wide, shrunk to them.
fn seen((w, h): (u32, u32), origin: (i32, i32), (x, y, cw, ch): (u32, u32, u32, u32), cell: u32) -> Option<Vec<u8>> {
    if let Some(px) = SCREEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|p| p.len() == (w * h * 4) as usize) {
        let mut out = Vec::with_capacity((cw * ch * 4) as usize);
        for cy in y..y + ch {
            for cx in x..x + cw {
                let at = |i: u32| ((cy * cell + i / cell).min(h - 1) * w + (cx * cell + i % cell).min(w - 1)) as usize * 4;
                out.extend((0..4).map(|c| ((0..cell * cell).map(|i| px[at(i) + c] as u32).sum::<u32>() / (cell * cell)) as u8));
            }
        }
        return Some(out);
    }
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: cw as i32, biHeight: -(ch as i32), biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let out = CreateDIBSection(Some(memory), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|bitmap| {
            let old = SelectObject(memory, bitmap.into());
            SetStretchBltMode(memory, HALFTONE);
            let k = cell as i32;
            let ok = StretchBlt(memory, 0, 0, cw as i32, ch as i32, Some(screen), origin.0 + x as i32 * k, origin.1 + y as i32 * k, cw as i32 * k, ch as i32 * k, SRCCOPY).as_bool();
            let _ = GdiFlush();
            let px = ok.then(|| std::slice::from_raw_parts(bits as *const u8, (cw * ch * 4) as usize).to_vec());
            SelectObject(memory, old);
            let _ = DeleteObject(bitmap.into());
            px
        });
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        out
    }
}

/// A picture cut and shrunk to cover `w` x `h`, centred: the desktop's own "Fill".
fn covered(pw: u32, ph: u32, px: &[u8], w: u32, h: u32) -> Vec<u8> {
    let k = (pw as f32 / w as f32).min(ph as f32 / h as f32);
    let (x0, y0) = ((pw as f32 - w as f32 * k) / 2.0, (ph as f32 - h as f32 * k) / 2.0);
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            // The mean of nine: a fine line in the picture is a grey one here, not there or missing.
            let mut sum = [0u32; 3];
            for (dx, dy) in (0..9).map(|i| ((i % 3) as f32 / 3.0 + 1.0 / 6.0, (i / 3) as f32 / 3.0 + 1.0 / 6.0)) {
                let sx = ((x0 + (x as f32 + dx) * k) as u32).min(pw - 1);
                let sy = ((y0 + (y as f32 + dy) * k) as u32).min(ph - 1);
                let i = ((sy * pw + sx) * 4) as usize;
                sum.iter_mut().zip(&px[i..i + 3]).for_each(|(s, c)| *s += *c as u32);
            }
            out.extend(sum.map(|s| (s / 9) as u8));
            out.push(255);
        }
    }
    out
}

/// Three box blurs each way: a Gaussian to the eye. The picture's edge pixels run on past it.
fn blur(px: &mut [u8], w: usize, h: usize, r: usize) {
    let mut line = vec![[0u32; 3]; w.max(h)];
    let mut pass = |px: &mut [u8], n: usize, at: &dyn Fn(usize) -> usize| {
        let r = r.min(n.saturating_sub(1) / 2).max(1).min(n - 1);
        for (i, l) in line[..n].iter_mut().enumerate() {
            let j = at(i);
            *l = [px[j] as u32, px[j + 1] as u32, px[j + 2] as u32];
        }
        let side = (2 * r + 1) as u32;
        for c in 0..3 {
            let get = |i: isize| line[i.clamp(0, n as isize - 1) as usize][c];
            let mut sum: u32 = (-(r as isize)..=r as isize).map(get).sum();
            for i in 0..n {
                px[at(i) + c] = ((sum + side / 2) / side) as u8;
                sum = sum + get(i as isize + r as isize + 1) - get(i as isize - r as isize);
            }
        }
    };
    if w < 2 || h < 2 {
        return;
    }
    for _ in 0..3 {
        for y in 0..h {
            pass(px, w, &|i| (y * w + i) * 4);
        }
        for x in 0..w {
            pass(px, h, &|i| (i * w + x) * 4);
        }
    }
}

fn texture(device: &ID3D11Device, w: u32, h: u32, bind: u32, mips: bool, format: DXGI_FORMAT) -> windows::core::Result<ID3D11Texture2D> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: !mips as u32,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind,
        MiscFlags: if mips { D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 } else { 0 },
        ..Default::default()
    };
    let mut t = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut t))? };
    t.ok_or_else(windows::core::Error::empty)
}

fn view(device: &ID3D11Device, t: &ID3D11Texture2D) -> windows::core::Result<ID3D11ShaderResourceView> {
    let desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_UNKNOWN,
        ViewDimension: D3D11_SRV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D11_TEX2D_SRV { MostDetailedMip: 0, MipLevels: u32::MAX } },
    };
    let mut v = None;
    unsafe { device.CreateShaderResourceView(t, Some(&desc), Some(&mut v))? };
    v.ok_or_else(windows::core::Error::empty)
}

fn with_painter<R>(gpu: &Gpu, f: impl FnOnce(&mut Painter) -> Result<R, String>) -> Result<R, String> {
    PAINTER.with(|p| {
        let mut p = p.borrow_mut();
        if p.is_none() {
            *p = Some(Painter::new(gpu.device()).map_err(|e| format!("skin: the device refused: {e}"))?);
        }
        f(p.as_mut().expect("just made"))
    })
}

/// A monitor went away: its writing goes with it.
pub fn forget(monitor: MonitorId) {
    PAINTER.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            p.contents.retain(|k, _| k.0 != monitor);
            p.desks.remove(&monitor);
            p.reliefs.remove(&monitor);
        }
    });
}

/// `monitor`'s empty desk is undressed: what it was drawn from is given back.
pub fn forget_under(monitor: MonitorId) {
    PAINTER.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            p.contents.remove(&(monitor, Layer::Under));
            p.reliefs.remove(&monitor);
        }
    });
}

/// No skin is worn: everything it kept on the card is given back.
pub fn release() {
    PAINTER.with(|p| *p.borrow_mut() = None);
}

// ------------------------------------------------------------------------------ the two passes

/// The size of a sheet that holds what is written as far as `far` on a monitor of `of`: in steps, or each
/// pixel more would be a new sheet.
pub fn sheet(far: (f32, f32), of: (u32, u32)) -> (u32, u32) {
    let up = |v: f32, most: u32| ((v.max(1.0) / 64.0).ceil() as u32 * 64).min(most);
    (up(far.0, of.0), up(far.1, of.1))
}

/// **The writing**: `draw` on a sheet of `size`, the top left of `monitor`'s picture of `of`, over nothing.
pub fn content<R>(gpu: &Gpu, monitor: (MonitorId, Layer), size: (u32, u32), of: (u32, u32), draw: impl FnOnce(&Kit) -> R) -> Result<R, String> {
    let bitmap = with_painter(gpu, |p| {
        if p.contents.get(&monitor).is_none_or(|c| c.size != size) {
            // The old sheet is given back before the new one is asked for.
            p.contents.remove(&monitor);
            let made = (|| -> Result<Content, String> {
                let texture = texture(gpu.device(), size.0, size.1, SEEN_AND_DRAWN, false, COLOUR).map_err(|e| format!("skin: a {size:?} texture: {e}"))?;
                let surface: IDXGISurface = texture.cast().map_err(|e| e.to_string())?;
                Ok(Content { bitmap: gpu.kit.bitmap_for(&surface, 96)?, view: view(gpu.device(), &texture).map_err(|e| e.to_string())?, size, of })
            })()?;
            p.contents.insert(monitor, made);
        }
        let c = p.contents.get_mut(&monitor).expect("just made");
        c.of = of;
        Ok(c.bitmap.clone())
    })?;
    gpu.kit.frame_in(&bitmap, 96, None, draw)
}

/// `monitor`'s writing again in `on` alone, on the sheet as it stands. `false`: there is none.
pub fn write_again(gpu: &Gpu, monitor: (MonitorId, Layer), on: Box2, draw: impl FnOnce(&Kit)) -> Result<bool, String> {
    let Some(bitmap) = with_painter(gpu, |p| Ok(p.contents.get(&monitor).map(|c| c.bitmap.clone())))? else { return Ok(false) };
    gpu.kit.frame_in(&bitmap, 96, Some(&[on]), draw)?;
    Ok(true)
}

/// Whether `monitor` has writing of a picture of this size to lay on the matter.
pub fn has_content(monitor: MonitorId, w: u32, h: u32) -> bool {
    PAINTER.with(|p| p.borrow().as_ref().and_then(|p| p.contents.get(&(monitor, Layer::Over))).is_some_and(|c| c.of == (w, h)))
}

/// **The matter**, on `target` (a back buffer): `stale` is emptied (`None`: all of it), then the
/// scene is made with `monitor`'s writing on it. The rectangles painted come back.
pub fn compose(gpu: &Gpu, monitor: (MonitorId, Layer), target: &ID3D11Texture2D, stale: Option<&[Box2]>, scene: &Scene) -> Result<Vec<Box2>, String> {
    let area = scene.area();
    compose_in(gpu, monitor, target, stale, scene, &area)?;
    Ok(area)
}

/// [`compose`] in the rectangles `area` alone.
pub fn compose_in(gpu: &Gpu, monitor: (MonitorId, Layer), target: &ID3D11Texture2D, stale: Option<&[Box2]>, scene: &Scene, area: &[Box2]) -> Result<(), String> {
    let device = gpu.device();
    let said = |e: windows::core::Error| format!("skin: {e}");
    with_painter(gpu, |p| {
        p.desk(device, monitor.0, (scene.w as u32, scene.h as u32), scene.scale).map_err(|e| format!("skin: the desk: {e}"))?;
        let Some((writing, paper)) = p.contents.get(&monitor).map(|c| (c.view.clone(), c.size)) else { return Err("skin: nothing was written".into()) };
        let size = |at: &Box2| ((at.w() / 2.0).ceil().max(1.0) as u32, (at.h() / 2.0).ceil().max(1.0) as u32);
        // Figures that come are the same shapes, fainter: a relief made of them does until there is twice as much to go by.
        let good = |r: &((u32, u32), u32, f32, ID3D11ShaderResourceView), (at, which, came): &(Box2, u32, f32)| (r.0, r.1) == (size(at), *which) && (*came <= r.2 || (*came < 2.0 * r.2 && *came < 1.0));
        if let Some((at, which, came)) = scene.figures.filter(|f| p.reliefs.get(&monitor.0).is_none_or(|r| !good(r, f))) {
            let uv = Box2::new(at.l / paper.0 as f32, at.t / paper.1 as f32, at.r / paper.0 as f32, at.b / paper.1 as f32);
            let view = p.soften(device, &writing, uv, size(&at), DXGI_FORMAT_R16_UNORM, 4.5 * scene.scale, 0.0, true).map_err(said)?;
            p.reliefs.insert(monitor.0, (size(&at), which, came, view));
        }
        let desk = p.desks.get_mut(&monitor.0).expect("just made");
        if monitor.1 == Layer::Over && scene.outs.is_empty() && !desk.watched {
            (desk.screen, desk.laid) = (None, None);
        }
        let under = desk.screen.as_ref().filter(|_| monitor.1 == Layer::Over).unwrap_or(&desk.wall);
        let seen = [Some(writing), Some(under.view.clone()), Some(under.soft.clone()), p.reliefs.get(&monitor.0).map(|r| r.3.clone())];
        let frame = scene.frame(paper, p.reliefs.get(&monitor.0).map_or(1.0, |r| r.2));
        let screen = Box2::new(0.0, 0.0, scene.w, scene.h);
        let stale = stale.unwrap_or(std::slice::from_ref(&screen));
        if !stale.is_empty() {
            p.clear(device, target, &screen, stale).map_err(said)?;
        }
        p.pass(device, target, &screen, seen, &p.ps_glass, 0, &frame, area).map_err(said)
    })
}

// ------------------------------------------------------------------------------ the focus ring

/// How far past its thickness the ring reaches, logical px ([`crate::shell::dress::reach`]).
pub const RING_REACH: f32 = 6.0;

/// **The focus ring on its surface**, device px: the window it is round and that window's corner, the ring's own
/// thickness, how far it laps over the window's hairline.
#[derive(Clone, Copy, Debug)]
pub struct Tube {
    pub hole: Box2,
    pub radius: f32,
    pub t: f32,
    pub lap: f32,
    pub rgb: u32,
    pub came: f32,
    pub a: f32,
    /// Where the surface's corner is on the monitor, and the monitor's size.
    pub at: (i32, i32),
    pub screen: (u32, u32),
    pub scale: f32,
    /// It lies in the air between windows, over the wallpaper; a floating window's is over whatever is there.
    pub wall: bool,
}

impl Tube {
    /// The four sides, where the shader runs: nothing of the window's inside, and no pixel twice.
    fn area(&self) -> Vec<Box2> {
        let out = self.hole.grow(self.t + RING_REACH * self.scale);
        // A round corner bows this far into the window's box.
        let inn = self.hole.grow(-(self.radius * 0.3 + self.lap + 1.0));
        if inn.is_empty() {
            return vec![out];
        }
        vec![Box2::new(out.l, out.t, out.r, inn.t), Box2::new(out.l, inn.b, out.r, out.b), Box2::new(out.l, inn.t, inn.l, inn.b), Box2::new(inn.r, inn.t, out.r, inn.b)]
    }
}

/// **The focus ring, a tube of glass**, on `target` of `size`: `stale` is emptied (`None`: all of it), the ring
/// is made, and `covers` are cut out of it - the pictures drawn above its window's. What it painted comes back.
pub fn ring(gpu: &Gpu, monitor: MonitorId, target: &ID3D11Texture2D, size: (i32, i32), stale: Option<&[Box2]>, tube: Option<&Tube>, covers: &[Box2]) -> Result<Vec<Box2>, String> {
    let device = gpu.device();
    let said = |e: windows::core::Error| format!("skin: the ring: {e}");
    with_painter(gpu, |p| {
        let all = Box2::new(0.0, 0.0, size.0 as f32, size.1 as f32);
        let stale = stale.unwrap_or(std::slice::from_ref(&all));
        if !stale.is_empty() {
            p.clear(device, target, &all, stale).map_err(said)?;
        }
        let Some(q) = tube else { return Ok(Vec::new()) };
        p.desk(device, monitor, q.screen, q.scale).map_err(said)?;
        let area: Vec<Box2> = q.area().into_iter().map(|b| b.intersect(&all)).filter(|b| !b.is_empty()).collect();
        let facts = RingFacts {
            hole: four(&q.hole),
            at: [q.at.0 as f32, q.at.1 as f32],
            screen: [q.screen.0 as f32, q.screen.1 as f32],
            tint: rgb(q.rgb),
            // A little more than a line has: it takes some width to be round.
            wide: q.t * 1.5 + q.scale * 0.5,
            radius: q.radius,
            unit: q.scale,
            came: q.came,
            shown: q.a,
            wall: q.wall as u8 as f32,
            lap: q.lap,
            none: [0.0; 2],
        };
        let wall = &p.desks[&monitor].wall;
        p.pass(device, target, &all, [None, Some(wall.view.clone()), Some(wall.soft.clone()), None], &p.ps_ring, 2, &facts, &area).map_err(said)?;
        let cut: Vec<Box2> = covers.iter().flat_map(|c| area.iter().map(move |a| a.intersect(c))).filter(|b| !b.is_empty()).collect();
        if !cut.is_empty() {
            p.clear(device, target, &all, &cut).map_err(said)?;
        }
        Ok(area)
    })
}

/// One ring in memory, premultiplied BGRA rows of `size` (shots and tests).
pub fn ring_offscreen(gpu: &Gpu, monitor: MonitorId, size: (i32, i32), tube: &Tube, covers: &[Box2]) -> Result<Vec<u8>, String> {
    let fail = |e: windows::core::Error| e.to_string();
    let target = texture(gpu.device(), size.0 as u32, size.1 as u32, D3D11_BIND_RENDER_TARGET.0 as u32, false, COLOUR).map_err(fail)?;
    ring(gpu, monitor, &target, size, None, Some(tube), covers)?;
    read_back(gpu.device(), &target, size.0 as u32, size.1 as u32).map_err(fail)
}

/// **One skinned frame in memory** (the offscreen shots and tests): premultiplied BGRA rows.
pub fn offscreen(gpu: &Gpu, monitor: (MonitorId, Layer), scene: &Scene) -> Result<Vec<u8>, String> {
    let (w, h) = (scene.w as u32, scene.h as u32);
    let fail = |e: windows::core::Error| e.to_string();
    let target = texture(gpu.device(), w, h, D3D11_BIND_RENDER_TARGET.0 as u32, false, COLOUR).map_err(fail)?;
    compose(gpu, monitor, &target, None, scene)?;
    read_back(gpu.device(), &target, w, h).map_err(fail)
}

/// What is written on `monitor`'s sheet now, premultiplied BGRA (tests).
pub fn written(gpu: &Gpu, monitor: (MonitorId, Layer)) -> Result<Vec<u8>, String> {
    let Some((view, size)) = with_painter(gpu, |p| Ok(p.contents.get(&monitor).map(|c| (c.view.clone(), c.size))))? else { return Err("nothing is written".into()) };
    let sheet: ID3D11Texture2D = unsafe { view.GetResource() }.and_then(|r| r.cast()).map_err(|e| e.to_string())?;
    read_back(gpu.device(), &sheet, size.0, size.1).map_err(|e| e.to_string())
}

/// **What one frame of the matter costs the card**, ms: the median of `n`, by the card's own clock (the
/// examples' stopwatch).
pub fn stopwatch(gpu: &Gpu, monitor: (MonitorId, Layer), scene: &Scene, n: u32) -> Result<f64, String> {
    let fail = |e: windows::core::Error| e.to_string();
    let target = texture(gpu.device(), scene.w as u32, scene.h as u32, D3D11_BIND_RENDER_TARGET.0 as u32, false, COLOUR).map_err(fail)?;
    let query = |kind| -> Result<ID3D11Query, String> {
        let mut q = None;
        unsafe { gpu.device().CreateQuery(&D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 }, Some(&mut q)) }.map_err(fail)?;
        q.ok_or_else(|| "no query".into())
    };
    let cx = unsafe { gpu.device().GetImmediateContext() }.map_err(fail)?;
    // Not there yet is S_FALSE, no error: `out` keeps what it held.
    fn wait<T: PartialEq + Copy>(cx: &ID3D11DeviceContext, q: &ID3D11Query, none: T) -> Result<T, String> {
        let mut out = none;
        while out == none {
            unsafe { cx.GetData(q, Some((&mut out as *mut T).cast()), std::mem::size_of::<T>() as u32, 0) }.map_err(|e| e.to_string())?;
        }
        Ok(out)
    }
    let clock = query(D3D11_QUERY_TIMESTAMP_DISJOINT)?;
    unsafe { cx.Begin(&clock) };
    let mut marks = Vec::new();
    for _ in 0..n {
        let (a, b) = (query(D3D11_QUERY_TIMESTAMP)?, query(D3D11_QUERY_TIMESTAMP)?);
        unsafe { cx.End(&a) };
        compose(gpu, monitor, &target, Some(&scene.area()), scene)?;
        unsafe { cx.End(&b) };
        marks.push((a, b));
    }
    unsafe { cx.End(&clock) };
    let rate = wait(&cx, &clock, D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default())?.Frequency as f64;
    let mut ms = marks.iter().map(|(a, b)| Ok((wait(&cx, b, 0u64)? - wait(&cx, a, 0u64)?) as f64 / rate * 1000.0)).collect::<Result<Vec<f64>, String>>()?;
    ms.sort_by(f64::total_cmp);
    Ok(ms[ms.len() / 2])
}

fn read_back(device: &ID3D11Device, t: &ID3D11Texture2D, w: u32, h: u32) -> windows::core::Result<Vec<u8>> {
    unsafe {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        t.GetDesc(&mut desc);
        (desc.Usage, desc.BindFlags, desc.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
        let mut staging = None;
        device.CreateTexture2D(&desc, None, Some(&mut staging))?;
        let staging: ID3D11Texture2D = staging.ok_or_else(windows::core::Error::empty)?;
        let cx = device.GetImmediateContext()?;
        cx.CopyResource(&staging, t);
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        cx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h as usize {
            out.extend_from_slice(std::slice::from_raw_parts((map.pData as *const u8).add(row * map.RowPitch as usize), w as usize * 4));
        }
        cx.Unmap(&staging, 0);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_facts_are_laid_out_as_the_shader_reads_them() {
        assert_eq!(std::mem::offset_of!(Frame, band), 16);
        assert_eq!(std::mem::offset_of!(Frame, caps), 80);
        assert_eq!(std::mem::size_of::<Frame>(), 80 + 16 * (2 * CAPS + 3 * PANELS + 2));
        assert_eq!((std::mem::offset_of!(RingFacts, tint), std::mem::offset_of!(RingFacts, radius), std::mem::size_of::<RingFacts>()), (32, 48, 80));
    }

    #[test]
    fn a_blur_keeps_a_flat_picture_and_the_mean_of_any_other() {
        let mut flat = [10, 20, 30, 255].repeat(20 * 12);
        blur(&mut flat, 20, 12, 5);
        assert_eq!(flat, [10, 20, 30, 255].repeat(20 * 12));
        // One white column spreads, evenly to both sides.
        let mut px = [0, 0, 0, 255].repeat(41 * 3);
        (0..3).for_each(|y| px[(y * 41 + 20) * 4] = 255);
        blur(&mut px, 41, 3, 3);
        assert!(px[20 * 4] < 60 && px[20 * 4] > px[14 * 4] && px[14 * 4] == px[26 * 4], "{:?}", &px[..41 * 4]);
        assert_eq!(px[3], 255, "opaque as it was");
        blur(&mut [1, 2, 3, 4], 1, 1, 9);
    }

    #[test]
    fn a_panel_grows_from_what_opened_it_and_passes_its_mark() {
        let (from, rest) = (Box2::new(100.0, 4.0, 200.0, 34.0), Box2::new(50.0, 46.0, 450.0, 346.0));
        let out = |t: f32| Out { kind: crate::model::drawers::Kind::Dashboard, rest, from, side: 0, wide: t, deep: t, round: 24.0 }.body();
        assert_eq!((out(0.0), out(1.0)), (from, rest));
        assert!(out(1.05).b > rest.b && out(0.5).w() > from.w() && out(0.5).w() < rest.w());
    }
}
