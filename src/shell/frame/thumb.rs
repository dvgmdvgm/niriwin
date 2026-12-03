//! **A live picture of a window in a drawer** (the active-window popout): a DWM thumbnail
//! on the frame's picture window, registered while a painter asks for it this frame and
//! dropped the frame it stops asking.

use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{
    DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_SOURCECLIENTAREAONLY, DWM_TNP_VISIBLE,
};

use crate::model::frame::Box2;
use crate::model::ids::MonitorId;

struct Thumb {
    monitor: MonitorId,
    source: isize,
    handle: isize,
    asked: bool,
}

static THUMBS: Mutex<Vec<Thumb>> = Mutex::new(Vec::new());

fn lock() -> std::sync::MutexGuard<'static, Vec<Thumb>> {
    THUMBS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A frame of `monitor` begins: nothing is asked for yet.
pub fn begin(monitor: MonitorId) {
    for t in lock().iter_mut().filter(|t| t.monitor == monitor) {
        t.asked = false;
    }
}

/// The frame is drawn: whatever was not asked for goes.
pub fn end(monitor: MonitorId) {
    lock().retain(|t| {
        if t.monitor == monitor && !t.asked {
            unsafe {
                let _ = DwmUnregisterThumbnail(t.handle);
            }
            false
        } else {
            true
        }
    });
}

/// How many thumbnails `monitor` shows now.
pub fn count(monitor: MonitorId) -> usize {
    lock().iter().filter(|t| t.monitor == monitor).count()
}

/// Show `source`'s picture fitted into `into` (device pixels of the picture window).
pub fn want(monitor: MonitorId, dest: isize, source: isize, into: Box2) {
    if source == 0 {
        return;
    }
    if dest == 0 || source == dest {
        return;
    }
    // One thumbnail per (monitor, window): the active-window popout and the Workspaces page
    // can show several at once.
    let mut list = lock();
    let handle = match list.iter_mut().find(|t| t.monitor == monitor && t.source == source) {
        Some(t) => {
            t.asked = true;
            t.handle
        }
        None => {
            let Ok(h) = (unsafe { DwmRegisterThumbnail(HWND(dest as *mut _), HWND(source as *mut _)) }) else { return };
            list.push(Thumb { monitor, source, handle: h, asked: true });
            h
        }
    };
    let size = unsafe { DwmQueryThumbnailSourceSize(handle) }.unwrap_or(SIZE { cx: 16, cy: 9 });
    let (sw, sh) = (size.cx.max(1) as f32, size.cy.max(1) as f32);
    let k = (into.w() / sw).min(into.h() / sh);
    let (w, h) = (sw * k, sh * k);
    let l = into.l + (into.w() - w) / 2.0;
    let t = into.t + (into.h() - h) / 2.0;
    let props = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_VISIBLE | DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY,
        rcDestination: RECT { left: l as i32, top: t as i32, right: (l + w) as i32, bottom: (t + h) as i32 },
        opacity: 255,
        fVisible: true.into(),
        fSourceClientAreaOnly: false.into(),
        ..Default::default()
    };
    unsafe {
        let _ = DwmUpdateThumbnailProperties(handle, &props);
    }
}
