//! Copied pictures: a clipboard DIB becomes a PNG in `.\data\clipboard\<hash>.png` (WIC, no
//! new crate), and a PNG there becomes a DIB again for a carry-out or a put-back. The model
//! only ever sees the PNG's path.

use std::path::{Path, PathBuf};

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat24bppBGR, IWICBitmapSource,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::SHCreateMemStream;

use crate::shell::log;

pub fn dir() -> PathBuf {
    log::data_dir().join("clipboard")
}

/// A path a history made, this one or the launcher's: the only kind that gets a `CF_DIB` beside its `CF_HDROP`.
pub fn is_ours(path: &Path) -> bool {
    crate::shell::rustauncher::is_picture(path) || path.parent() == Some(dir().as_path()) && path.extension().is_some_and(|e| e == "png")
}

/// Delete every file in the folder that is not in `keep` (nothing kept empties it).
pub fn sweep(keep: &[PathBuf]) {
    if let Ok(entries) = std::fs::read_dir(dir()) {
        for e in entries.flatten() {
            if !keep.contains(&e.path()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn wide(p: &Path) -> Vec<u16> {
    p.to_string_lossy().encode_utf16().chain([0]).collect()
}

fn factory() -> Option<IWICImagingFactory> {
    unsafe {
        // WIC is free-threaded; whichever apartment this thread already has will do.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()
    }
}

/// A packed DIB (`CF_DIB` bytes) written as `<hash of the DIB>.png`; the path, which already
/// exists when the same picture came before.
pub fn save(dib: &[u8]) -> Option<PathBuf> {
    // FNV-1a written out: `DefaultHasher` is not stable across toolchains, and the name is the
    // dedup key.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in dib {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let path = dir().join(format!("{h:016x}.png"));
    if path.exists() {
        return Some(path);
    }
    std::fs::create_dir_all(dir()).ok()?;
    encode(dib, &path).ok().map(|()| path)
}

/// Where the pixels start in the .bmp made of a packed DIB, and that file's size. The header
/// fields come off the clipboard: checked, and a DIB whose pixels start past its end is refused.
pub fn pixel_offset(dib: &[u8]) -> Option<(u32, u32)> {
    if dib.len() < 40 {
        return None;
    }
    let u32_at = |i: usize| u32::from_le_bytes(dib[i..i + 4].try_into().unwrap());
    let (size, bpp, compression, used) = (u32_at(0), u16::from_le_bytes([dib[14], dib[15]]), u32_at(16), u32_at(32));
    let colors = if used > 0 { used } else if bpp <= 8 { 1 << bpp } else { 0 };
    // BITMAPINFOHEADER proper carries its bitfield masks after the header; V4/V5 inside it.
    let masks = if compression == 3 && size == 40 { 12 } else { 0 };
    let offset = colors.checked_mul(4)?.checked_add(14 + masks)?.checked_add(size)?;
    let total = u32::try_from(dib.len()).ok()?.checked_add(14)?;
    (size >= 40 && offset <= total).then_some((offset, total))
}

fn encode(dib: &[u8], path: &Path) -> windows::core::Result<()> {
    let (offset, total) = pixel_offset(dib).ok_or_else(windows::core::Error::empty)?;
    // The packed DIB is a .bmp without its file header; WIC reads it as one.
    let mut bmp = Vec::with_capacity(dib.len() + 14);
    bmp.extend(*b"BM");
    bmp.extend(total.to_le_bytes());
    bmp.extend([0u8; 4]);
    bmp.extend(offset.to_le_bytes());
    bmp.extend(dib);
    unsafe {
        let wic = factory().ok_or_else(windows::core::Error::empty)?;
        let stream = SHCreateMemStream(Some(&bmp)).ok_or_else(windows::core::Error::empty)?;
        let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let source = bgr24(&wic, &decoder.GetFrame(0)?.cast()?)?;
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h)?;
        let file = wic.CreateStream()?;
        let name = wide(path);
        file.InitializeFromFilename(PCWSTR(name.as_ptr()), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&file, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        frame.WriteSource(&source, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}

/// Opaque 24-bit BGR: a DIB's alpha byte is unreliable, and a PNG that is see-through where
/// the source was not is worse than a flat one.
fn bgr24(wic: &IWICImagingFactory, from: &IWICBitmapSource) -> windows::core::Result<IWICBitmapSource> {
    unsafe {
        let c = wic.CreateFormatConverter()?;
        c.Initialize(from, &GUID_WICPixelFormat24bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        c.cast()
    }
}

/// A history PNG as a packed 24-bit bottom-up DIB.
pub fn dib_of(path: &Path) -> Option<Vec<u8>> {
    unsafe {
        let wic = factory()?;
        let name = wide(path);
        let decoder = wic
            .CreateDecoderFromFilename(PCWSTR(name.as_ptr()), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let source = bgr24(&wic, &decoder.GetFrame(0).ok()?.cast().ok()?).ok()?;
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h).ok()?;
        let stride = (w * 3 + 3) & !3;
        let mut px = vec![0u8; (stride * h) as usize];
        source.CopyPixels(std::ptr::null(), stride, &mut px).ok()?;
        let mut out = Vec::with_capacity(40 + px.len());
        for v in [40u32, w, h, 1 | 24 << 16, 0, px.len() as u32, 0, 0, 0, 0] {
            out.extend(v.to_le_bytes());
        }
        for row in px.chunks_exact(stride as usize).rev() {
            out.extend(row);
        }
        Some(out)
    }
}

/// Premultiplied BGRA rows (`w * 4` bytes each) written as a PNG - the offscreen bar shots.
pub fn png_of_bgra(w: u32, h: u32, bgra: &[u8], path: &Path) -> windows::core::Result<()> {
    use windows::Win32::Graphics::Imaging::GUID_WICPixelFormat32bppPBGRA;
    unsafe {
        let wic = factory().ok_or_else(windows::core::Error::empty)?;
        let bitmap = wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPBGRA, w * 4, bgra)?;
        let file = wic.CreateStream()?;
        let name = wide(path);
        file.InitializeFromFilename(PCWSTR(name.as_ptr()), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&file, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        let mut format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut format)?;
        let source: IWICBitmapSource = bitmap.cast()?;
        frame.WriteSource(&bgr24(&wic, &source)?, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}
