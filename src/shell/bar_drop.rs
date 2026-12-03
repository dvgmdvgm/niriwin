//! The bar as an OLE drop target (**content drag**, ADR 0006): the only way the program
//! learns that a carried load has reached the top bar.
//!
//! Nearly bare. The target reports and decides nothing, and answers `DROPEFFECT_NONE`
//! everywhere except over the *Shelf* zone with a shelvable load (`DROPEFFECT_COPY`), so
//! the source never sees a drop it could act on elsewhere. When the answer is "none", OLE
//! ends the drag with `DragLeave` rather than `Drop`, which is why button-up and `Esc` come
//! from the hooks instead - and why `Drop` only ever arrives over *Shelf*.
//!
//! Registered on the thread that owns the bar window - the pump's, whose message loop OLE
//! delivers the calls through (measured by spike 01, `.scratch/content-drag/spec.md`).

use std::cell::Cell;

use windows::core::{implement, Ref};
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::{
    IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, TYMED_HGLOBAL,
};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::ReleaseStgMedium;
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Ole::{
    IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, RevokeDragDrop, DROPEFFECT,
    DROPEFFECT_COPY, DROPEFFECT_NONE,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::core::w;

use crate::model::events::LoadItem;
use crate::shell::{bar, carry};

const CF_UNICODETEXT: u16 = 13;
const CF_HDROP: u16 = 15;

#[implement(IDropTarget)]
struct BarDrop(isize, Cell<bool>);

impl BarDrop {
    fn hwnd(&self) -> HWND {
        HWND(self.0 as *mut _)
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for BarDrop_Impl {
    fn DragEnter(
        &self,
        obj: Ref<'_, IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        // Our own carry-out is not shelvable: the Shelf zone must not slide the panel back.
        let shelvable = obj.as_ref().is_some_and(shelvable) && !carry::active();
        self.1.set(shelvable);
        bar::drag_enter(self.hwnd(), shelvable);
        unsafe { *effect = DROPEFFECT_NONE };
        Ok(())
    }

    fn DragOver(
        &self,
        _keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let on_shelf = bar::drag_over(self.hwnd(), pt.x, pt.y);
        // Our own carry-out dropped back on the Shelf would duplicate the item.
        unsafe { *effect = if on_shelf && self.1.get() && !carry::active() { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        bar::drag_leave(self.hwnd());
        Ok(())
    }

    fn Drop(
        &self,
        obj: Ref<'_, IDataObject>,
        _keys: MODIFIERKEYS_FLAGS,
        _pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> windows::core::Result<()> {
        let items = obj.as_ref().map(items).unwrap_or_default();
        bar::drag_drop(self.hwnd(), items);
        unsafe { *effect = DROPEFFECT_COPY };
        Ok(())
    }
}

/// Overview's window as a drop target that only witnesses the load: it accepts nothing, so
/// a release over the picture ends with `DragLeave` and drops nothing.
#[implement(IDropTarget)]
struct Witness(crate::model::ids::MonitorId);

#[allow(non_snake_case)]
impl IDropTarget_Impl for Witness_Impl {
    fn DragEnter(&self, _: Ref<'_, IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        bar::drag_witness(self.0);
        unsafe { *effect = DROPEFFECT_NONE };
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe { *effect = DROPEFFECT_NONE };
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        Ok(())
    }

    fn Drop(&self, _: Ref<'_, IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe { *effect = DROPEFFECT_NONE };
        Ok(())
    }
}

/// Make overview's window on `monitor` a witnessing drop target. Runs on the window's thread.
pub fn register_witness(hwnd: HWND, monitor: crate::model::ids::MonitorId) {
    unsafe {
        let _ = OleInitialize(None);
        let target: IDropTarget = Witness(monitor).into();
        let _ = RegisterDragDrop(hwnd, &target);
    }
}

/// Whether the load carries something the shelf can keep: files, text or a link.
fn shelvable(obj: &IDataObject) -> bool {
    let url = unsafe { RegisterClipboardFormatW(w!("UniformResourceLocatorW")) };
    [CF_HDROP as u32, CF_UNICODETEXT as u32, url].into_iter().any(|cf| {
        let fmt = FORMATETC {
            cfFormat: cf as u16,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        unsafe { obj.QueryGetData(&fmt) }.is_ok()
    })
}

/// Pull one global-memory format out of the load.
fn fetch(obj: &IDataObject, cf: u32) -> Option<STGMEDIUM> {
    let fmt = FORMATETC {
        cfFormat: cf as u16,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    unsafe { obj.GetData(&fmt) }.ok()
}

/// A wide string out of a `CF_UNICODETEXT`-shaped format.
fn wide_text(obj: &IDataObject, cf: u32) -> Option<String> {
    let mut m = fetch(obj, cf)?;
    let text = unsafe {
        let p = GlobalLock(m.u.hGlobal) as *const u16;
        let t = (!p.is_null()).then(|| {
            let len = (0..).take_while(|i| *p.add(*i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
        });
        let _ = GlobalUnlock(m.u.hGlobal);
        ReleaseStgMedium(&mut m);
        t
    };
    text.filter(|t| !t.is_empty())
}

/// What the load carries, as values: its files, else its link, else its text. One item - a
/// load is one thing the user picked up.
fn items(obj: &IDataObject) -> Vec<LoadItem> {
    if let Some(mut m) = fetch(obj, CF_HDROP as u32) {
        let hdrop = HDROP(unsafe { m.u.hGlobal.0 });
        let n = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
        let paths: Vec<std::path::PathBuf> = (0..n)
            .filter_map(|i| {
                let len = unsafe { DragQueryFileW(hdrop, i, None) } as usize;
                let mut buf = vec![0u16; len + 1];
                unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) };
                buf.truncate(len);
                (len > 0).then(|| String::from_utf16_lossy(&buf).into())
            })
            .collect();
        unsafe { ReleaseStgMedium(&mut m) };
        if !paths.is_empty() {
            let bytes = paths.iter().filter_map(|p| std::fs::metadata(p).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
            let folder = paths.iter().any(|p| p.is_dir());
            return vec![LoadItem::Files(paths, bytes, folder)];
        }
    }
    let url = unsafe { RegisterClipboardFormatW(w!("UniformResourceLocatorW")) };
    if let Some(link) = wide_text(obj, url) {
        return vec![LoadItem::Link(link)];
    }
    wide_text(obj, CF_UNICODETEXT as u32).map(LoadItem::Text).into_iter().collect()
}

/// Make `hwnd` a drop target. Must run on the thread that owns the window.
pub fn register(hwnd: HWND) {
    unsafe {
        let _ = OleInitialize(None);
        let target: IDropTarget = BarDrop(hwnd.0 as isize, Cell::new(false)).into();
        let _ = RegisterDragDrop(hwnd, &target);
    }
}

/// Undo [`register`], before the window is destroyed.
pub fn revoke(hwnd: HWND) {
    unsafe {
        let _ = RevokeDragDrop(hwnd);
    }
}
