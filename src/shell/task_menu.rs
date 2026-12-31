//! **The Tasks widget's right-click menu**, native, from [`crate::model::tasks::menu`]; the choice is
//! carried out here (a close, a pin edit) or handed to the model (a move). Win32 only here, thin,
//! checked by hand.

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, SetForegroundWindow, TrackPopupMenu, HMENU, MF_GRAYED, MF_POPUP, MF_STRING, TPM_RETURNCMD,
    TPM_RIGHTBUTTON,
};

use crate::model::ids::MonitorId;
use crate::model::tasks::{menu, with_pin, Choice, Item};

/// Pops the menu of task number `index` of the widget `w` (flat widget index `flat`) on `monitor`, owned
/// by `owner`, and does what is chosen. Blocks until the menu closes.
pub fn open(owner: isize, monitor: MonitorId, w: &crate::model::bar_widgets::Widget, flat: usize, ident: crate::model::tasks::Ident) {
    let (snap, eligible) = {
        let st = crate::shell::frame::state();
        (st.snaps.iter().find(|s| s.monitor == monitor).cloned(), crate::shell::task_windows::eligible())
    };
    let Some(snap) = snap else { return };
    let tasks = crate::model::tasks::fold(&snap.tasks, &eligible, &w.task_settings(), monitor);
    let Some(t) = crate::model::tasks::find(&tasks, ident) else { return };
    let labels: Vec<String> = (0..10).map(|n| snap.pills.get(n).map_or_else(|| crate::model::settings::slot_label(n, None), |p| p.label.clone())).collect();
    let here = t.windows.first().and_then(|w| snap.tasks.placed.iter().find(|p| p.id == w.id)).map(|p| p.ws);
    let m = menu(t, &labels, here);
    if m.items.is_empty() {
        return;
    }
    let chosen = unsafe {
        let Ok(root) = CreatePopupMenu() else { return };
        // Ids are 1-based positions in `ptrs`; 0 is "nothing chosen".
        let append = |menu: HMENU, it: &Item, shown: &mut Vec<*const Item>| {
            shown.push(it as *const Item);
            let flags = if it.enabled { MF_STRING } else { MF_STRING | MF_GRAYED };
            let _ = AppendMenuW(menu, flags, shown.len(), PCWSTR(HSTRING::from(it.label.as_str()).as_ptr()));
        };
        let mut ptrs: Vec<*const Item> = Vec::new();
        for it in &m.items {
            append(root, it, &mut ptrs);
        }
        if !m.moves.is_empty() {
            if let Ok(sub) = CreatePopupMenu() {
                for it in &m.moves {
                    append(sub, it, &mut ptrs);
                }
                let _ = AppendMenuW(root, MF_POPUP, sub.0 as usize, PCWSTR(HSTRING::from("Move to workspace").as_ptr()));
            }
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(HWND(owner as _));
        let cmd = track(root, p, owner);
        let _ = DestroyMenu(root);
        ptrs.get(cmd.wrapping_sub(1)).map(|p| (**p).choice.clone())
    };
    let Some(choice) = chosen else { return };
    match choice {
        Choice::Close(w) => {
            crate::shell::place::close(w);
        }
        Choice::CloseAll(ws) => ws.into_iter().for_each(|w| {
            crate::shell::place::close(w);
        }),
        Choice::Pin(exe) => pin(flat, &w.pinned, &exe, true),
        Choice::Unpin(exe) => pin(flat, &w.pinned, &exe, false),
        Choice::Move(w, ws) => crate::shell::frame::ask_move(monitor, w, ws),
    }
}

fn pin(flat: usize, pins: &[String], exe: &str, on: bool) {
    use crate::model::configurator::Intent;
    use crate::model::shell_config::{WidgetEdit, WIDGETS};
    let op = WidgetEdit::SetPins { index: flat, pins: with_pin(pins, exe, on) };
    crate::shell::config_ui::post(Intent::Edit(WIDGETS, crate::model::settings::Value::Widget(op)));
    crate::shell::config_ui::post(Intent::Apply);
}

static OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a menu of the Tasks widget is up: the band it hangs from stays.
pub fn is_open() -> bool {
    OPEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// The native menu at `p`; blocks until it closes.
unsafe fn track(menu: HMENU, p: POINT, owner: isize) -> usize {
    OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
    let cmd = unsafe { TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, HWND(owner as _), None) };
    OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
    cmd.0 as usize
}

/// The tasks of widget `w` past its first `shown` (the "+N" cell), as a native list; the one chosen is
/// clicked as if it had stood in the row. Blocks until the menu closes.
pub fn open_hidden(owner: isize, monitor: MonitorId, w: &crate::model::bar_widgets::Widget, shown: usize) {
    let (snap, eligible) = {
        let st = crate::shell::frame::state();
        (st.snaps.iter().find(|s| s.monitor == monitor).cloned(), crate::shell::task_windows::eligible())
    };
    let Some(snap) = snap else { return };
    let tasks = crate::model::tasks::fold(&snap.tasks, &eligible, &w.task_settings(), monitor);
    let rest = tasks.get(shown..).unwrap_or_default();
    if rest.is_empty() {
        return;
    }
    let cmd = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        for (n, t) in rest.iter().enumerate() {
            let name = t.windows.first().map(|w| w.title.clone()).or_else(|| t.exe.clone()).unwrap_or_default();
            let _ = AppendMenuW(menu, MF_STRING, n + 1, PCWSTR(HSTRING::from(name.as_str()).as_ptr()));
        }
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(HWND(owner as _));
        let cmd = track(menu, p, owner);
        let _ = DestroyMenu(menu);
        cmd
    };
    if let Some(t) = cmd.checked_sub(1).and_then(|n| rest.get(n)) {
        crate::shell::frame::run_task(monitor, crate::model::tasks::click(t));
    }
}
