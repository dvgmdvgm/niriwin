//! The Windows shell's own thumbnail for a path (`IShellItemImageFactory`), as RGBA pixels.
//! Without `SIIGBF_THUMBNAILONLY` the shell falls back to the file's icon, then the type's, so
//! a picture comes back for any path that exists. Local only: the shell reads the file, never
//! a network address of ours. Blocking - call it off the UI thread.

use std::ffi::c_void;

use windows::core::HSTRING;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK};

/// `(width, height, RGBA)` of the shell's picture of `path`, at most about `side` pixels a side.
pub fn load(path: &str, side: i32) -> Option<(u32, u32, Vec<u8>)> {
    // Balanced only when this call initialised the apartment (not on RPC_E_CHANGED_MODE).
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let out = picture(path, side);
    if com {
        unsafe { CoUninitialize() };
    }
    out
}

fn picture(path: &str, side: i32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let bitmap = item.GetImage(SIZE { cx: side, cy: side }, SIIGBF_BIGGERSIZEOK).ok()?;
        let mut info = BITMAP::default();
        let got = GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut c_void));
        let (w, h) = (info.bmWidth, info.bmHeight);
        let out = (got != 0 && w > 0 && h > 0).then(|| {
            let mut px = vec![0u8; w as usize * h as usize * 4];
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = GetDC(None);
            let lines = GetDIBits(dc, bitmap, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
            ReleaseDC(None, dc);
            (lines != 0).then(|| {
                // BGRA -> RGBA; a bitmap that never had alpha comes back all zero, not invisible.
                let opaque = px.chunks_exact(4).all(|p| p[3] == 0);
                for p in px.chunks_exact_mut(4) {
                    p.swap(0, 2);
                    if opaque {
                        p[3] = 0xFF;
                    }
                }
                (w as u32, h as u32, px)
            })
        });
        let _ = DeleteObject(bitmap.into());
        out.flatten()
    }
}
