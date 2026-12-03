//! Carrying a shelf item out: our process as an OLE **drag source** (ADR 0006).
//!
//! The model hands over a value (`PlacementIntent::CarryOut`); this turns it into an
//! `IDataObject` and runs `DoDragDrop` - on a thread of its own, because the call blocks
//! until the drop and the pump has to keep hearing the hooks meanwhile (they are what
//! opens and closes the ordinary content drag this becomes). Files allow copy and move,
//! text and links copy only; the target decides, as for the original.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::{implement, w, BOOL, HRESULT};
use windows::Win32::Foundation::{
    DATA_S_SAMEFORMATETC, DV_E_FORMATETC, DRAGDROP_S_CANCEL, DRAGDROP_S_DROP,
    DRAGDROP_S_USEDEFAULTCURSORS, E_NOTIMPL, E_OUTOFMEMORY, GlobalFree, OLE_E_ADVISENOTSUPPORTED, S_OK,
};
use windows::Win32::System::Com::{
    IAdviseSink, IDataObject, IDataObject_Impl, IEnumFORMATETC, IEnumSTATDATA, DVASPECT_CONTENT,
    FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{
    DoDragDrop, IDropSource, IDropSource_Impl, OleInitialize, OleUninitialize, ReleaseStgMedium, DROPEFFECT,
    DROPEFFECT_COPY, DROPEFFECT_MOVE,
};
use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, ReleaseCapture, VK_ESCAPE};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Shell::SHCreateStdEnumFmtEtc;

use crate::shell::picture;
use crate::model::events::{CarryEnd, DomainEvent, LoadItem, ShelfItem};

const CF_UNICODETEXT: u16 = 13;
const CF_HDROP: u16 = 15;
const CF_DIB: u16 = 8;

/// Our own carry-out is running: the bar's Shelf must refuse it, or it would copy the item.
static CARRYING: AtomicBool = AtomicBool::new(false);

/// The running carry-out is a clipboard entry: it may become a shelf item.
static FROM_HISTORY: AtomicBool = AtomicBool::new(false);

/// Whether the Shelf zone and the panel must refuse what is being dragged: only a shelf
/// item's own carry-out, never a clipboard entry's.
pub fn active() -> bool {
    CARRYING.load(Ordering::Relaxed) && !FROM_HISTORY.load(Ordering::Relaxed)
}

/// Carry-outs that ended since the pump last looked: the item and how it ended.
static ENDED: Mutex<Vec<(u64, CarryEnd)>> = Mutex::new(Vec::new());

/// The ends the drag threads left, as events for the model.
pub fn pump(at_ms: u64) -> Vec<DomainEvent> {
    let ended = std::mem::take(&mut *ENDED.lock().unwrap_or_else(|e| e.into_inner()));
    ended.into_iter().map(|(id, end)| DomainEvent::CarryOutEnded { id, end, at_ms }).collect()
}

/// Start the drag of these items, as one. Returns at once; the drag lives on its own thread.
pub fn start(items: &[ShelfItem], from_history: bool, press_thread: u32) {
    let ids: Vec<u64> = items.iter().map(|i| i.id).collect();
    let loads: Vec<LoadItem> = items.iter().map(|i| i.load.clone()).collect();
    FROM_HISTORY.store(from_history, Ordering::Relaxed);
    CARRYING.store(true, Ordering::Relaxed);
    std::thread::spawn(move || unsafe {
        let me = GetCurrentThreadId();
        // The press was made on the panel thread's queue; the drag's modal loop only hears
        // the button come up if the two queues share input state.
        let attached = AttachThreadInput(me, press_thread, true).as_bool();
        // Shared now, so the capture the press took can be let go of from here.
        let _ = ReleaseCapture();
        let _ = OleInitialize(None);
        let told = Arc::new(Mutex::new((None, None)));
        let data: IDataObject = Data(formats_all(&loads), told.clone()).into();
        let source: IDropSource = Source.into();
        // A move would take the history's own PNG out of its folder, or leave a text behind.
        let movable = |l: &LoadItem| matches!(l, LoadItem::Files(p, _, _) if !(p.len() == 1 && picture::is_ours(&p[0])));
        let allowed = if loads.iter().all(movable) { DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0) } else { DROPEFFECT_COPY };
        let mut done = DROPEFFECT(0);
        let result = DoDragDrop(&data, &source, allowed, &mut done);
        let (performed, logical) = *told.lock().unwrap_or_else(|e| e.into_inner());
        let end = CarryEnd::of(result == DRAGDROP_S_DROP, done.0, logical.or(performed));
        ENDED.lock().unwrap_or_else(|e| e.into_inner()).extend(ids.iter().map(|&id| (id, end)));
        OleUninitialize();
        if attached {
            let _ = AttachThreadInput(me, press_thread, false);
        }
        CARRYING.store(false, Ordering::Relaxed);
    });
}

fn wide(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// The item as clipboard formats: each a clipboard format id and its bytes.
pub(crate) fn formats(load: &LoadItem) -> Vec<(u16, Vec<u8>)> {
    match load {
        LoadItem::Files(paths, _, _) => {
            // DROPFILES: offset of the list, point, non-client flag, wide flag; then the
            // paths, each NUL-ended, and one more NUL.
            let mut b = Vec::new();
            for v in [20u32, 0, 0, 0, 1] {
                b.extend(v.to_le_bytes());
            }
            for p in paths {
                b.extend(wide(&p.to_string_lossy()));
            }
            b.extend([0, 0]);
            let mut out = vec![(CF_HDROP, b)];
            // A picture the history saved is offered as a picture too: editors and chats take
            // the DIB, Explorer takes the file.
            if let [p] = paths.as_slice() {
                if picture::is_ours(p) {
                    out.extend(picture::dib_of(p).map(|d| (CF_DIB, d)));
                }
            }
            out
        }
        LoadItem::Text(t) => vec![(CF_UNICODETEXT, wide(t))],
        LoadItem::Link(l) => {
            let url = unsafe { RegisterClipboardFormatW(w!("UniformResourceLocatorW")) } as u16;
            vec![(url, wide(l)), (CF_UNICODETEXT, wide(l))]
        }
    }
}

/// Several loads as one data object: every file in one `CF_HDROP`, every text and link in one
/// `CF_UNICODETEXT`, line by line; the target takes the format it understands. One load keeps
/// its own formats.
pub(crate) fn formats_all(loads: &[LoadItem]) -> Vec<(u16, Vec<u8>)> {
    if let [one] = loads {
        return formats(one);
    }
    let mut paths: Vec<std::path::PathBuf> = Vec::new();
    let mut texts: Vec<&str> = Vec::new();
    for load in loads {
        match load {
            LoadItem::Files(p, _, _) => paths.extend(p.iter().filter(|p| !paths.contains(p)).cloned().collect::<Vec<_>>()),
            LoadItem::Text(t) | LoadItem::Link(t) => texts.push(t),
        }
    }
    let mut out = if paths.is_empty() { Vec::new() } else { formats(&LoadItem::Files(paths, 0, false)) };
    if !texts.is_empty() {
        out.push((CF_UNICODETEXT, wide(&texts.join("\r\n"))));
    }
    out
}

#[implement(IDataObject)]
struct Data(Vec<(u16, Vec<u8>)>, Told);

/// What the target wrote with `SetData`: (performed, logical performed) drop effect.
type Told = Arc<Mutex<(Option<u32>, Option<u32>)>>;

impl Data {
    fn find(&self, f: &FORMATETC) -> Option<&Vec<u8>> {
        let ok = f.dwAspect == DVASPECT_CONTENT.0 && f.tymed & TYMED_HGLOBAL.0 as u32 != 0;
        self.0.iter().find(|(cf, _)| ok && *cf == f.cfFormat).map(|(_, b)| b)
    }
}

impl IDataObject_Impl for Data_Impl {
    fn GetData(&self, f: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
        let bytes = self.find(unsafe { &*f }).ok_or(DV_E_FORMATETC)?;
        unsafe {
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let p = GlobalLock(h) as *mut u8;
            if p.is_null() {
                let _ = GlobalFree(Some(h));
                return Err(E_OUTOFMEMORY.into());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
            let _ = GlobalUnlock(h);
            let mut m = STGMEDIUM::default();
            m.tymed = TYMED_HGLOBAL.0 as u32;
            m.u.hGlobal = h;
            Ok(m)
        }
    }

    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn QueryGetData(&self, f: *const FORMATETC) -> HRESULT {
        if self.find(unsafe { &*f }).is_some() { S_OK } else { DV_E_FORMATETC }
    }

    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, out: *mut FORMATETC) -> HRESULT {
        unsafe { (*out).ptd = std::ptr::null_mut() };
        DATA_S_SAMEFORMATETC
    }

    // An optimized move (Explorer, same volume) ends with DROPEFFECT_NONE from DoDragDrop and
    // reports what it did only here.
    fn SetData(&self, f: *const FORMATETC, m: *const STGMEDIUM, release: BOOL) -> windows::core::Result<()> {
        unsafe {
            let raw = m as *mut STGMEDIUM;
            let (f, m) = (&*f, &*m);
            let slot = |name| RegisterClipboardFormatW(name) as u16 == f.cfFormat;
            let logical = slot(w!("Logical Performed DropEffect"));
            if !(logical || slot(w!("Performed DropEffect"))) || m.tymed != TYMED_HGLOBAL.0 as u32 {
                return Err(E_NOTIMPL.into());
            }
            let h = m.u.hGlobal;
            let p = GlobalLock(h) as *const u32;
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            let v = p.read_unaligned();
            let _ = GlobalUnlock(h);
            let mut t = self.1.lock().unwrap_or_else(|e| e.into_inner());
            if logical { t.1 = Some(v) } else { t.0 = Some(v) }
            if release.as_bool() {
                // Frees the medium the way its tymed says, and honours pUnkForRelease.
                ReleaseStgMedium(raw);
            }
            Ok(())
        }
    }

    fn EnumFormatEtc(&self, direction: u32) -> windows::core::Result<IEnumFORMATETC> {
        if direction != 1 {
            return Err(E_NOTIMPL.into()); // DATADIR_GET only
        }
        let all: Vec<FORMATETC> = self
            .0
            .iter()
            .map(|(cf, _)| FORMATETC {
                cfFormat: *cf,
                ptd: std::ptr::null_mut(),
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
            })
            .collect();
        unsafe { SHCreateStdEnumFmtEtc(&all) }
    }

    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: windows::core::Ref<'_, IAdviseSink>) -> windows::core::Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn DUnadvise(&self, _: u32) -> windows::core::Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }

    fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}

#[implement(IDropSource)]
struct Source;

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        // `escape` is only true when Esc reaches this thread's queue, and keyboard input goes
        // to the foreground thread - never ours, the shelf does not activate. Ask the key itself.
        if escape.as_bool() || unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } as u16 & 0x8000 != 0 {
            DRAGDROP_S_CANCEL
        } else if keys.0 & MK_LBUTTON.0 == 0 {
            DRAGDROP_S_DROP
        } else {
            S_OK
        }
    }

    fn GiveFeedback(&self, _: DROPEFFECT) -> HRESULT {
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(f: &[(u16, Vec<u8>)]) -> Option<String> {
        let (_, b) = f.iter().find(|(cf, _)| *cf == CF_UNICODETEXT)?;
        let w: Vec<u16> = b.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
        Some(String::from_utf16_lossy(&w))
    }

    fn files_of(f: &[(u16, Vec<u8>)]) -> Vec<String> {
        let Some((_, b)) = f.iter().find(|(cf, _)| *cf == CF_HDROP) else { return Vec::new() };
        let w: Vec<u16> = b[20..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        w.split(|&u| u == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }

    #[test]
    fn several_loads_are_one_list_of_files_and_one_text() {
        let f = formats_all(&[
            LoadItem::Files(vec![r"C:\a.txt".into(), r"C:\b.txt".into()], 0, false),
            LoadItem::Text("one".into()),
            LoadItem::Files(vec![r"C:\b.txt".into(), r"C:\c.txt".into()], 0, false),
            LoadItem::Link("https://x.y".into()),
        ]);
        assert_eq!(files_of(&f), [r"C:\a.txt", r"C:\b.txt", r"C:\c.txt"], "union, in order, once each");
        assert_eq!(text_of(&f).as_deref(), Some("one\r\nhttps://x.y"));
    }

    #[test]
    fn texts_alone_offer_no_files_and_one_load_keeps_its_own_formats() {
        let f = formats_all(&[LoadItem::Text("a".into()), LoadItem::Text("b".into())]);
        assert!(files_of(&f).is_empty());
        assert_eq!(text_of(&f).as_deref(), Some("a\r\nb"));
        let link = LoadItem::Link("https://x.y".into());
        assert_eq!(formats_all(std::slice::from_ref(&link)), formats(&link));
    }
}
