//! Clipboard history, the shell's half: a clipboard-format listener on the session window
//! (only while history is on), and the reading of what was copied into a value the model
//! keeps. The model sees `DomainEvent::ClipboardChanged` and never an HGLOBAL.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::w;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HWND};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
    OpenClipboard, RegisterClipboardFormatW, RemoveClipboardFormatListener, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

use crate::model::events::{DomainEvent, LoadItem};
use crate::shell::{carry, lifecycle, overlay, picture, rustauncher};

const CF_UNICODETEXT: u32 = 13;
const CF_HDROP: u32 = 15;
const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;

/// History is on in the config.
static WANT: AtomicBool = AtomicBool::new(false);
/// The listener is registered.
static LISTENING: AtomicBool = AtomicBool::new(false);
/// An update arrived that the pump has not read yet.
static DIRTY: AtomicBool = AtomicBool::new(false);

/// `WM_CLIPBOARDUPDATE` reached the session window: the pump reads it (a window procedure
/// may not reach the model).
pub fn updated() {
    DIRTY.store(true, Ordering::Relaxed);
    // Each copy is an occasion to see whether the launcher is there ([`rustauncher`]).
    if !rustauncher::lends() {
        rustauncher::look_again();
    }
    overlay::wake();
}

/// The config's switch; the listener follows on the pump's next turn.
pub fn set_enabled(on: bool) {
    WANT.store(on, Ordering::Relaxed);
    overlay::wake();
}

/// The listener kept in step with the switch, then what was copied since the last turn.
pub fn pump(at_ms: u64) -> Vec<DomainEvent> {
    let want = WANT.load(Ordering::Relaxed);
    if want != LISTENING.load(Ordering::Relaxed) {
        // The session window is made before the first config lands or just after it; a miss
        // is retried on the next turn.
        if let Ok(hwnd) = unsafe { FindWindowW(lifecycle::SESSION_WINDOW_CLASS, None) } {
            let ok = unsafe {
                if want { AddClipboardFormatListener(hwnd) } else { RemoveClipboardFormatListener(hwnd) }
            };
            if ok.is_ok() {
                LISTENING.store(want, Ordering::Relaxed);
            }
        }
    }
    // While the history shown is the launcher's, it hears the copies.
    if !want || !DIRTY.swap(false, Ordering::Relaxed) || rustauncher::lends() {
        return Vec::new();
    }
    read().map(|load| DomainEvent::ClipboardChanged { load, at_ms }).into_iter().collect()
}

/// Put loads on the clipboard as one, in the formats a carry-out of them offers; false when
/// the clipboard stayed busy. A history entry put back comes back through the listener as a
/// change and the model lifts the entry; no echo guard.
pub fn put(loads: &[LoadItem]) -> bool {
    unsafe {
        // Another program may hold the clipboard for a moment, as when reading it.
        if !(0..5).any(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            OpenClipboard(Some(lifecycle_hwnd())).is_ok()
        }) {
            return false;
        }
        let _ = EmptyClipboard();
        let mut formats = carry::formats_all(loads);
        // A picture of the launcher's goes out as its file too, and would come back to it as one; several cards
        // inserted together would come back as one more entry made of them. This is the launcher's own mark for
        // what it need not keep again.
        let picture = matches!(loads, [LoadItem::Files(p, _, _)] if p.len() == 1 && rustauncher::is_picture(&p[0]));
        if picture || loads.len() > 1 && rustauncher::lends() {
            formats.push((RegisterClipboardFormatW(w!("Rustauncher")) as u16, vec![1]));
        }
        for (cf, bytes) in formats {
            if let Ok(global) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) {
                let at = GlobalLock(global) as *mut u8;
                if at.is_null() {
                    let _ = GlobalFree(Some(global));
                    continue;
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
                let _ = GlobalUnlock(global);
                // The clipboard owns the memory once this succeeds; otherwise it is still ours.
                if SetClipboardData(u32::from(cf), Some(HANDLE(global.0))).is_err() {
                    let _ = GlobalFree(Some(global));
                }
            }
        }
        let _ = CloseClipboard();
    }
    true
}

fn lifecycle_hwnd() -> HWND {
    unsafe { FindWindowW(lifecycle::SESSION_WINDOW_CLASS, None) }.unwrap_or_default()
}

/// What the clipboard holds now, files before text; `None` for private content, for nothing
/// we keep, or when the clipboard stayed busy.
fn read() -> Option<LoadItem> {
    unsafe {
        // The source may still hold the clipboard right after announcing it.
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(Some(HWND::default())).is_ok() {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if !opened {
            return None;
        }
        let load = read_open();
        let _ = CloseClipboard();
        load
    }
}

unsafe fn read_open() -> Option<LoadItem> {
    let named = |n: windows::core::PCWSTR| RegisterClipboardFormatW(n);
    if IsClipboardFormatAvailable(named(w!("ExcludeClipboardContentFromMonitorProcessing"))).is_ok() {
        return None;
    }
    let include = named(w!("CanIncludeInClipboardHistory"));
    if let Ok(h) = GetClipboardData(include) {
        let at = GlobalLock(windows::Win32::Foundation::HGLOBAL(h.0)) as *const u32;
        let zero = !at.is_null() && at.read_unaligned() == 0;
        let _ = GlobalUnlock(windows::Win32::Foundation::HGLOBAL(h.0));
        if zero {
            return None;
        }
    }
    if let Ok(h) = GetClipboardData(CF_HDROP) {
        let drop = HDROP(h.0);
        let n = DragQueryFileW(drop, u32::MAX, None);
        let paths: Vec<PathBuf> = (0..n)
            .map(|i| {
                let mut buf = vec![0u16; DragQueryFileW(drop, i, None) as usize + 1];
                let len = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                PathBuf::from(String::from_utf16_lossy(&buf[..len]))
            })
            .collect();
        if !paths.is_empty() {
            let bytes = paths.iter().filter_map(|p| p.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
            let folder = paths.iter().any(|p| p.is_dir());
            return Some(LoadItem::Files(paths, bytes, folder));
        }
    }
    // DIB before DIBV5: Windows synthesizes either from the other, and the plain one has no
    // alpha to misread.
    for cf in [CF_DIB, CF_DIBV5] {
        if let Ok(h) = GetClipboardData(cf) {
            let global = windows::Win32::Foundation::HGLOBAL(h.0);
            let at = GlobalLock(global) as *const u8;
            let path = (!at.is_null()).then(|| picture::save(std::slice::from_raw_parts(at, GlobalSize(global)))).flatten();
            let _ = GlobalUnlock(global);
            if let Some(path) = path {
                let bytes = path.metadata().map_or(0, |m| m.len());
                return Some(LoadItem::Files(vec![path], bytes, false));
            }
        }
    }
    let h: HANDLE = GetClipboardData(CF_UNICODETEXT).ok()?;
    let global = windows::Win32::Foundation::HGLOBAL(h.0);
    let at = GlobalLock(global) as *const u16;
    if at.is_null() {
        return None;
    }
    // The terminator is the sender's promise; the block's size is the bound.
    let (mut len, max) = (0, GlobalSize(global) / 2);
    while len < max && *at.add(len) != 0 {
        len += 1;
    }
    let text = String::from_utf16_lossy(std::slice::from_raw_parts(at, len));
    let _ = GlobalUnlock(global);
    (!text.trim().is_empty()).then_some(LoadItem::Text(text))
}
