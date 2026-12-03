//! **A program's icon**: a full executable path in, its pixels out - and the program's
//! first cache on disk.
//!
//! The bar draws *columns*, and a column is identified by the program its windows run
//! (`model::bar`). So the icon here is the **executable's**, not a window's: two windows
//! of one program must produce one picture, and `overlay::icon_of` answers per
//! `HWND` and cannot.
//!
//! Four facts carry the file:
//!
//! * **The path is the key.** Two programs of the same file name in two directories are
//!   two programs (CONTEXT.md, *Window rule*), so nothing here ever shortens the path.
//!   The consequence is stated in the ticket and is the one thing needing a live pair of
//!   eyes: a program whose path changes between runs simply misses the cache and is read
//!   off disk again. That is a cold cache, never a wrong icon.
//! * **Two layers, and the memory one answers every paint.** A repaint may not touch the
//!   file system, and the bar repaints on every workspace change.
//! * **The cached form is pixels, and always was.** The 32-bit BGRA the icon rasterises to
//!   is what the disk cache holds and what the caller draws with directly (ticket 19: the
//!   bar's surface is composed and has no HDC for an `HICON` to be drawn onto, so nothing
//!   here rebuilds one any more). No image format is parsed or produced anywhere in the
//!   program.
//! * **The alpha channel is repaired on the way in.** A legacy icon carries its
//!   transparency in a 1-bit mask and leaves every alpha byte zero; handed back
//!   unrepaired it draws as fully transparent, which is the difference between an icon
//!   and a blank.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

use crate::shell::log;

/// The subdirectory under the data folder. Nothing else in the program writes binary
/// files, so this is the one place `.\data\` holds something a person cannot read.
const DIR: &str = "icons";

/// A ceiling on what will be cached, in pixels a side. A 256x256 icon is a quarter of a
/// megabyte of BGRA and nothing on a bar is drawn bigger than its own height.
const MAX: i32 = 256;

/// Path to (width, height, BGRA pixels), keyed by the lower-cased executable path.
/// `None` is cached too and on purpose - an executable that has no icon, or that we may
/// not read, must not be opened again on every repaint. Linear: a desktop runs tens of
/// distinct programs, not thousands.
static CACHE: Mutex<Vec<(String, Option<(i32, i32, Vec<u8>)>)>> = Mutex::new(Vec::new());

/// **The whole of the public surface.** `None` means "no icon for this program", which
/// the bar draws as a window glyph (`widgets::program_icon`): a blank reads as nothing there.
pub fn icon_for(exe: &str) -> Option<(i32, i32, Vec<u8>)> {
    if exe.is_empty() {
        return None;
    }
    let key = exe.to_lowercase();
    if let Some((_, v)) = lock().iter().find(|(k, _)| *k == key) {
        return v.clone();
    }
    let made = from_disk(&key).or_else(|| from_exe(exe, &key));
    lock().push((key, made.clone()));
    made
}

/// **The tab strip's icon source** (ticket `look/21`): a window's own *class* icon,
/// already in hand as the `isize` [`crate::shell::overlay::icon_of`] reads, dumped to
/// the same BGRA pixels [`icon_for`] caches for the bar. No file and no cache of its own
/// - the strip repaints on a tab switching, not on every frame, and the handle costs
/// nothing further to read from.
pub fn icon_from_handle(icon: isize) -> Option<(i32, i32, Vec<u8>)> {
    if icon == 0 {
        return None;
    }
    // Once per handle: the overview asks every frame, and `dump` is a GDI round trip.
    let mut cache = HANDLES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, v)) = cache.iter().find(|(k, _)| *k == icon) {
        return v.clone();
    }
    let made = dump(HICON(icon as *mut c_void));
    cache.push((icon, made.clone()));
    made
}

/// Drop [`icon_from_handle`]'s cache: a class that went away may hand its `HICON` value to the next
/// one, and a stale bitmap would then be drawn for it. Called as an overview session ends, the
/// span a handle is asked about every frame.
pub fn forget_handles() {
    HANDLES.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// [`icon_from_handle`]'s cache, bounded by the session it is asked in ([`forget_handles`]).
static HANDLES: Mutex<Vec<(isize, Option<(i32, i32, Vec<u8>)>)>> = Mutex::new(Vec::new());

// -------------------------------------------------------------------------------------
// The two layers
// -------------------------------------------------------------------------------------

fn dir() -> PathBuf {
    let d = log::data_dir().join(DIR);
    let _ = std::fs::create_dir_all(&d);
    d
}

/// The cache file for one path. The name is a hash and the hash is written out here
/// rather than taken from `DefaultHasher`, whose value is explicitly not stable across
/// toolchains - a cache that goes cold on a compiler upgrade is a cache nobody measured.
///
/// ponytail: a 64-bit collision would show one program wearing another's icon; a
/// length-prefixed path inside the file would settle it, if it is ever seen.
fn file(key: &str) -> PathBuf {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    dir().join(format!("{h:016x}"))
}

fn from_disk(key: &str) -> Option<(i32, i32, Vec<u8>)> {
    let raw = std::fs::read(file(key)).ok()?;
    if raw.len() < 8 {
        return None;
    }
    let w = i32::from_le_bytes(raw[0..4].try_into().ok()?);
    let h = i32::from_le_bytes(raw[4..8].try_into().ok()?);
    if w <= 0 || h <= 0 || w > MAX || h > MAX {
        return None;
    }
    let want = (w as usize) * (h as usize) * 4;
    if raw.len() - 8 != want {
        return None;
    }
    Some((w, h, raw[8..].to_vec()))
}

fn from_exe(exe: &str, key: &str) -> Option<(i32, i32, Vec<u8>)> {
    let wide: Vec<u16> = exe.encode_utf16().chain(std::iter::once(0)).collect();
    let mut large = HICON::default();
    // The large icon only. The small one is 16 px and the bar is drawn at a size derived
    // from its own height, so scaling down beats scaling up.
    let got = unsafe { ExtractIconExW(PCWSTR(wide.as_ptr()), 0, Some(&mut large), None, 1) };
    if got == 0 || large.is_invalid() {
        return None;
    }
    let dumped = dump(large);
    // Only the pixels are kept from here on (ticket 19); the `HICON` itself is litter
    // the moment they are read out of it.
    unsafe {
        let _ = DestroyIcon(large);
    }
    if let Some((w, h, ref px)) = dumped {
        let mut out = Vec::with_capacity(px.len() + 8);
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        out.extend_from_slice(px);
        let _ = std::fs::write(file(key), out);
    }
    dumped
}

// -------------------------------------------------------------------------------------
// Pixels in and out of an HICON
// -------------------------------------------------------------------------------------

/// A 32-bit top-down header for `w` by `h`. Top-down on both sides of the round trip, so
/// nothing anywhere has to know which way up a DIB is.
fn header(w: i32, h: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// The icon's own bitmaps, read straight rather than drawn: `DrawIconEx` onto a 32-bit
/// surface leaves a legacy icon's alpha at zero with no way to tell that apart from a
/// genuinely transparent picture, and the mask is the answer to exactly that.
fn dump(icon: HICON) -> Option<(i32, i32, Vec<u8>)> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let colour = info.hbmColor;
        let mask = info.hbmMask;
        let out = (|| {
            // A pure black-and-white icon has no colour bitmap at all. Rare enough to
            // decline rather than to grow a second path for.
            if colour.is_invalid() {
                return None;
            }
            let mut bm = BITMAP::default();
            let read = GetObjectW(
                colour.into(),
                core::mem::size_of::<BITMAP>() as i32,
                Some(&mut bm as *mut _ as *mut c_void),
            );
            let (w, h) = (bm.bmWidth, bm.bmHeight);
            if read == 0 || w <= 0 || h <= 0 || w > MAX || h > MAX {
                return None;
            }
            let mut px = bits(colour, w, h)?;
            // Every alpha byte zero means the icon never had an alpha channel, not that
            // it is invisible. The mask says which pixels are transparent: set where the
            // window shows through, clear where the icon paints.
            if px.chunks_exact(4).all(|p| p[3] == 0) {
                let m = bits(mask, w, h)?;
                for (p, q) in px.chunks_exact_mut(4).zip(m.chunks_exact(4)) {
                    p[3] = if q[0] == 0 { 0xFF } else { 0 };
                }
            }
            Some((w, h, px))
        })();
        let _ = DeleteObject(colour.into());
        let _ = DeleteObject(mask.into());
        out
    }
}

fn bits(bitmap: HBITMAP, w: i32, h: i32) -> Option<Vec<u8>> {
    unsafe {
        let mut px = vec![0u8; (w as usize) * (h as usize) * 4];
        let mut bi = header(w, h);
        let dc = GetDC(None);
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            h as u32,
            Some(px.as_mut_ptr() as *mut c_void),
            &mut bi,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, dc);
        (lines != 0).then_some(px)
    }
}

fn lock() -> std::sync::MutexGuard<'static, Vec<(String, Option<(i32, i32, Vec<u8>)>)>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}
