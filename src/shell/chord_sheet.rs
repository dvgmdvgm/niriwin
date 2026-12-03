//! **The chord sheet in pixels** (`.scratch/hotkey-overlay/spec.md`): one click-through
//! window over the focused monitor, a plank centred in it, drawn the way KeyTip badges are
//! (GDI over a colour key, palette colours, no shadow). What the rows say and when the sheet
//! shows is [`crate::model::chord_sheet`]'s; this file only paints what it is handed.

use std::sync::Mutex;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, CreateSolidBrush, DeleteObject, FillRect, FrameRect, GetObjectW,
    GetTextExtentPoint32W, GetTextMetricsW, InvalidateRect, SelectObject, SetBkMode, SetTextColor,
    TextOutW, HDC, HGDIOBJ, LOGFONTW, TEXTMETRICW, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, SetLayeredWindowAttributes, SetWindowPos, ShowWindow,
    HTTRANSPARENT, HWND_TOPMOST, LWA_COLORKEY, MA_NOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SW_SHOWNOACTIVATE,
    WM_MOUSEACTIVATE, WM_NCHITTEST, WM_PAINT,
};

use crate::model::chord_sheet::Sheet;
use crate::model::config::{mix, Palette};
use crate::model::geom::Rect;
use crate::shell::overlay;

const CLASS: windows::core::PCWSTR = w!("NiriWinChordSheet");

/// The hole: every pixel of this colour is not drawn at all.
const KEY: u32 = 0x00FF_00FF;

struct Picture {
    sheet: Option<Sheet>,
    background: u32,
    foreground: u32,
    stroke: u32,
}

static PICTURE: Mutex<Picture> = Mutex::new(Picture { sheet: None, background: 0, foreground: 0, stroke: 0 });

/// The window standing now. Pump thread only.
static WINDOW: Mutex<Option<(isize, Rect)>> = Mutex::new(None);

/// **Draw this sheet** centred on `monitor` (device pixels). Reuses the window while the
/// monitor stays the same.
pub fn show(sheet: &Sheet, monitor: Rect, palette: &Palette) {
    {
        let mut p = lock(&PICTURE);
        p.sheet = Some(sheet.clone());
        p.background = palette.background;
        p.foreground = palette.foreground;
        p.stroke = palette.stroke();
    }
    // Taken out and put back: the window procedure locks it, and Win32 may call that from
    // inside any call below.
    let current = lock(&WINDOW).take();
    if let Some((h, mon)) = current {
        if mon == monitor {
            let _ = unsafe { InvalidateRect(Some(HWND(h as *mut _)), None, true) };
            *lock(&WINDOW) = current;
            return;
        }
        let _ = unsafe { DestroyWindow(HWND(h as *mut _)) };
    }
    let at = (monitor.x as i32, monitor.y as i32, monitor.w as i32, monitor.h as i32);
    let Some(h) = overlay::open(CLASS, w!("NiriWin Chord Sheet"), Some(wnd_proc), overlay::Brush::Solid(KEY), overlay::EX_CLICK_THROUGH, at)
    else {
        return;
    };
    unsafe {
        let _ = SetLayeredWindowAttributes(h, COLORREF(KEY), 0, LWA_COLORKEY);
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), at.0, at.1, at.2, at.3, SWP_NOACTIVATE);
        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
    }
    *lock(&WINDOW) = Some((h.0 as isize, monitor));
}

/// **Back on top** of an overlay that has just come up over it (the curtain of a
/// workspace switch made while the sheet is held). Async: the caller is the render
/// thread, and a send to the pump's window from there could wait on the pump.
pub fn lift() {
    if let Some((h, _)) = *lock(&WINDOW) {
        let _ = unsafe {
            SetWindowPos(HWND(h as *mut _), Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS)
        };
    }
}

pub fn hide() {
    lock(&PICTURE).sheet = None;
    if let Some((h, _)) = lock(&WINDOW).take() {
        let _ = unsafe { DestroyWindow(HWND(h as *mut _)) };
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_PAINT => {
            let size = lock(&WINDOW).map(|(_, m)| (m.w as i32, m.h as i32));
            overlay::paint(hwnd, KEY, |hdc| {
                if let Some(size) = size {
                    draw(hdc, size);
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

fn extent(hdc: HDC, text: &[u16]) -> (i32, i32) {
    let mut size = Default::default();
    let _ = unsafe { GetTextExtentPoint32W(hdc, text, &mut size) };
    (size.cx, size.cy)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The plank: the held set large on top, then one `key -> verb` line per row.
fn draw(hdc: HDC, (width, height): (i32, i32)) {
    let p = lock(&PICTURE);
    let Some(sheet) = p.sheet.as_ref() else { return };
    unsafe {
        let body = overlay::ui_font();
        // The title: the body font at twice the size, made for this paint and dropped after.
        let mut face = LOGFONTW::default();
        GetObjectW(body, std::mem::size_of::<LOGFONTW>() as i32, Some(&mut face as *mut _ as *mut _));
        face.lfHeight *= 2;
        face.lfWidth = 0;
        let big = CreateFontIndirectW(&face);

        SelectObject(hdc, body);
        SetBkMode(hdc, TRANSPARENT);
        let mut tm = TEXTMETRICW::default();
        let _ = GetTextMetricsW(hdc, &mut tm);
        let line = tm.tmHeight + tm.tmHeight / 4;
        let pad = tm.tmHeight;

        let keys: Vec<Vec<u16>> = sheet.rows.iter().map(|r| wide(&r.key)).collect();
        let verbs: Vec<Vec<u16>> = sheet.rows.iter().map(|r| wide(&format!("\u{2192}  {}", r.verb))).collect();
        let key_w = keys.iter().map(|k| extent(hdc, k).0).max().unwrap_or(0);
        let gap = tm.tmAveCharWidth * 2;
        let rows_w = key_w + gap + verbs.iter().map(|v| extent(hdc, v).0).max().unwrap_or(0);
        let title = wide(&sheet.title);
        SelectObject(hdc, HGDIOBJ(big.0));
        let (title_w, title_h) = extent(hdc, &title);
        SelectObject(hdc, body);

        let w = rows_w.max(title_w) + 2 * pad;
        let h = title_h + pad + line * sheet.rows.len() as i32 + 2 * pad;
        let (x, y) = ((width - w) / 2, ((height - h) / 2).max(0));
        let plank = RECT { left: x, top: y, right: x + w, bottom: y + h };
        let fill = CreateSolidBrush(COLORREF(overlay::bgr(p.background)));
        let edge = CreateSolidBrush(COLORREF(overlay::bgr(p.stroke)));
        FillRect(hdc, &plank, fill);
        FrameRect(hdc, &plank, edge);

        let ink = overlay::bgr(p.foreground);
        let dim = overlay::bgr(mix(p.background, p.foreground, 0.45));
        SetTextColor(hdc, COLORREF(ink));
        SelectObject(hdc, HGDIOBJ(big.0));
        let _ = TextOutW(hdc, x + pad, y + pad, &title);
        SelectObject(hdc, body);
        let mut ty = y + pad + title_h + pad;
        for (k, v) in keys.iter().zip(&verbs) {
            SetTextColor(hdc, COLORREF(ink));
            let _ = TextOutW(hdc, x + pad + key_w - extent(hdc, k).0, ty, k);
            SetTextColor(hdc, COLORREF(dim));
            let _ = TextOutW(hdc, x + pad + key_w + gap, ty, v);
            ty += line;
        }
        let _ = DeleteObject(fill.into());
        let _ = DeleteObject(edge.into());
        let _ = DeleteObject(big.into());
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
