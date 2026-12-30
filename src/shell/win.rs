//! Reading windows. Every property the predicates need, and nothing else.
//!
//! Two rules this module exists to enforce:
//!
//! * **Geometry is always extended frame bounds.** `GetWindowRect` is never called
//!   here - it lies by 7 px on three sides, and mixing the two is meaningless unless
//!   the process is per-monitor-DPI-aware v2 (issue 04).
//! * **An unreadable property is a refusal, not a guess** - so every read that can
//!   fail clears `readable` instead of substituting a default.

use std::collections::{HashMap, HashSet};

use crate::model::geom::Rect;

use windows::core::PWSTR;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, SetLastError, HANDLE, HWND, LPARAM, POINT, RECT, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken,
    QueryFullProcessImageNameW,
    PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetClassNameW, GetShellWindow, GetWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, GetWindowTextW, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible, WindowFromPoint,
    GA_ROOT, GWL_EXSTYLE, GWL_STYLE, GW_OWNER,
};

use crate::model::attrs::{Identity, WindowAttrs};
use crate::model::ids::WindowId;

/// Must be the first thing the process does: without v2 the arithmetic between
/// window rects and extended frame bounds is nonsense (issue 04).
pub fn set_dpi_awareness_v2() -> bool {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_ok() }
}

pub fn window_id(hwnd: HWND) -> WindowId {
    WindowId(hwnd.0 as usize as u64)
}

pub fn rect_of(r: RECT) -> Rect {
    Rect::from_edges(r.left as f64, r.top as f64, r.right as f64, r.bottom as f64)
}

pub fn hwnd_of(id: WindowId) -> HWND {
    HWND(id.0 as usize as *mut core::ffi::c_void)
}

/// **Somebody else's window, and not the desktop itself.** The two the keyboard's
/// requests to reality must never be aimed at: a window of this process - our own bar
/// and overlays, which `collect` skips for the same reason - and the shell's desktop
/// window, which holds the foreground whenever nothing else does.
pub fn is_a_stranger(hwnd: HWND) -> bool {
    if hwnd.is_invalid() || hwnd == unsafe { GetShellWindow() } {
        return false;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid != 0 && pid != unsafe { GetCurrentProcessId() }
}

/// Every top-level window on the desktop. This is the mandatory 1 s rescan's payload
/// - it insures against lost hook events instead of replacing them (issue 04).
pub fn top_level_windows() -> Vec<HWND> {
    let mut out: Vec<HWND> = Vec::with_capacity(768);
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut out as *mut Vec<HWND> as isize));
    }
    out
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    // **Our own windows are skipped**, which is the rescan's half of the rule the
    // WinEvent hooks already carry as `WINEVENT_SKIPOWNPROCESS`. Not an optimisation:
    // `GetWindowTextW` reads the cached caption only for a *foreign* window: for a
    // window of this process it sends `WM_GETTEXT` and blocks until the owning thread
    // pumps. The overlays belong to the renderer thread, which pumps once per 500 ms
    // while nothing is animating, so each of them cost the rescan half a second -
    // measured at 2.1 s of rescan against 40 ms once they are out, with the pump thread
    // saturated and every chord and every pointer event waiting behind it.
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == GetCurrentProcessId() {
        return true.into();
    }
    let out = &mut *(lparam.0 as *mut Vec<HWND>);
    out.push(hwnd);
    true.into()
}

/// Extended frame bounds - the only geometry this program ever reads.
/// Windows' own verdict that the window's thread has stopped answering (no message
/// taken for about 5 s). A flag read: it sends the window nothing and cannot block.
pub fn is_hung(hwnd: HWND) -> bool {
    unsafe { IsHungAppWindow(hwnd) }.as_bool()
}

pub fn frame_bounds(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    let ok = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut r as *mut RECT as *mut core::ffi::c_void,
            core::mem::size_of::<RECT>() as u32,
        )
    };
    ok.ok().map(|_| r)
}

/// Reality's authorship, distinguished by the iconic flag and never by coordinates:
/// the -32000 convention scales with monitor DPI (issue 18).
pub fn is_minimized(hwnd: HWND) -> bool {
    unsafe { IsIconic(hwnd).as_bool() }
}

fn wide_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// `None` is "could not be read", and a real window's class is never empty - so zero
/// characters back is the failure and not a window whose class is the empty string.
fn class_name(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 256];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    (n > 0).then(|| wide_to_string(&buf[..n as usize]))
}

pub fn title(hwnd: HWND) -> String {
    // For a foreign top-level window this reads the cached caption; it does not send
    // WM_GETTEXT, so a hung application cannot block us here. **For a window of this
    // process it does send it**, and blocks until that window's thread pumps - so never
    // call this on one of our own overlays. `top_level_windows` keeps them out.
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    wide_to_string(&buf[..n.max(0) as usize])
}

/// **One window's identity, read at a point on the desktop** - the whole of the window
/// picker's read path, and the only read in this file that is not part of a rescan.
///
/// Not [`Reader::read`], and not a widening of it. That one takes `&mut self` for a memo
/// cleared once per rescan and answers about a window the program is *observing*; the
/// picker asks about one window, once, and about any window at all - a window some tier
/// refused is exactly the window a person points a crosshair at.
///
/// `None` for a point on a window of this process. Two reasons, and either alone would
/// be enough: a rule can never match a window of ours (they are never observed), and
/// `GetWindowTextW` on one of our own windows *sends* `WM_GETTEXT` and blocks until that
/// window's thread pumps - which, for the configurator, is the thread asking.
pub fn identity_at(x: i32, y: i32) -> Option<Identity> {
    let hwnd = unsafe { WindowFromPoint(POINT { x, y }) };
    if hwnd.is_invalid() {
        return None;
    }
    // The point lands on whatever child control is under it; a rule is about the top
    // level, which is the only thing the layout ever sees.
    let top = match unsafe { GetAncestor(hwnd, GA_ROOT) } {
        t if t.is_invalid() => hwnd,
        t => t,
    };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(top, Some(&mut pid)) };
    if pid == unsafe { GetCurrentProcessId() } {
        return None;
    }
    let exe = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) => {
            let path = process_exe(h);
            unsafe {
                let _ = CloseHandle(h);
            }
            path
        }
        Err(_) => None,
    };
    Some(Identity {
        class: class_name(top),
        exe,
        // `Some` even when empty, exactly as a rescan reads it: an application with no
        // caption *has* a title, and only that difference makes a negation safe.
        title: Some(title(top)),
    })
}

/// **The executable behind a window**, its full path (the Frame shell's popouts).
pub fn exe_of(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) => {
            let path = process_exe(h);
            unsafe {
                let _ = CloseHandle(h);
            }
            path
        }
        Err(_) => None,
    }
}

/// Per-process facts, memoised for as long as the process has a window on the desktop.
///
/// **PID reuse is impossible to observe because the handle stays open**: Windows never
/// hands a PID to a new process while a handle to the old one is held, so a cached PID
/// always names the process it was read from. Neither fact can change in a process's
/// lifetime. Clearing the map on every rescan instead was 2/3 of the rescan's Win32 cost
/// (4.4 ms -> 1.5 ms a pass on 687 windows, `examples/bench.rs`).
struct ProcessFacts {
    elevated: bool,
    /// The **full** path. Since issue 20 it travels on the record as part of the
    /// window's identity, where a rule reads it; the file name is what `exe-ends-with`
    /// is for, and truncating here would take the choice away from the user.
    exe: Option<String>,
    /// `None` when the process could not be opened: such an entry lives one pass.
    handle: Option<HANDLE>,
}

/// [`Reader::glance`]. Visible is a style bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glance {
    pid: u32,
    style: isize,
    ex_style: isize,
    owner: isize,
}

pub struct Reader {
    shell_window: HWND,
    self_elevated: bool,
    processes: HashMap<u32, ProcessFacts>,
    /// The PIDs read since the last rescan began. A process none of whose windows was
    /// read in a whole pass has no window left: its entry and handle go.
    read: HashSet<u32>,
}

impl Drop for Reader {
    fn drop(&mut self) {
        for f in self.processes.values() {
            close(f);
        }
    }
}

fn close(f: &ProcessFacts) {
    if let Some(h) = f.handle {
        unsafe { let _ = CloseHandle(h); };
    }
}

impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}

impl Reader {
    pub fn new() -> Self {
        Reader {
            shell_window: unsafe { GetShellWindow() },
            self_elevated: process_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false),
            processes: HashMap::new(),
            read: HashSet::new(),
        }
    }

    pub fn self_elevated(&self) -> bool {
        self.self_elevated
    }

    /// Called at the start of every full rescan.
    pub fn begin_rescan(&mut self) {
        let read = std::mem::take(&mut self.read);
        self.processes.retain(|pid, f| {
            let keep = f.handle.is_some() && read.contains(pid);
            if !keep {
                close(f);
            }
            keep
        });
        // The shell window is re-read: explorer.exe restarts and hands out a new one.
        self.shell_window = unsafe { GetShellWindow() };
    }

    /// One window, whole: what the predicates read **and** its identity, which the
    /// window rules read and the log line is derived from. All three parts of identity
    /// were already being read here for that log line, so it costs no new call.
    pub fn read(&mut self, hwnd: HWND) -> WindowAttrs {
        let id = window_id(hwnd);
        let mut a = WindowAttrs::unreadable(id);

        a.is_window = unsafe { IsWindow(Some(hwnd)).as_bool() };
        if !a.is_window {
            // Nothing else is readable about a dead handle, and nothing else needs to
            // be: tier 1a refuses it. Identity stays entirely unread, which is what
            // keeps a rule's negation from matching a window nobody can name.
            a.readable = true;
            return a;
        }
        a.is_shell_window = hwnd == self.shell_window;

        let style = match window_long(hwnd, GWL_STYLE.0) {
            Some(v) => v,
            None => return self.unreadable(hwnd, a),
        };
        let ex_style = match window_long(hwnd, GWL_EXSTYLE.0) {
            Some(v) => v,
            None => return self.unreadable(hwnd, a),
        };
        a.style = style as u32;
        a.ex_style = ex_style as u32;

        a.has_owner = unsafe { GetWindow(hwnd, GW_OWNER) }
            .map(|o| !o.is_invalid())
            .unwrap_or(false);
        a.visible = unsafe { IsWindowVisible(hwnd).as_bool() };

        let mut cloaked: u32 = 0;
        let cloak_read = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                &mut cloaked as *mut u32 as *mut core::ffi::c_void,
                core::mem::size_of::<u32>() as u32,
            )
        };
        if cloak_read.is_err() {
            return self.unreadable(hwnd, a);
        }
        // Any nonzero cloak value counts - shell, inherited, or foreign desktop.
        a.cloaked = cloaked != 0;

        let mut pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        a.self_elevated = self.self_elevated;
        let facts = self.process_facts(pid);
        a.target_elevated = facts.elevated;
        let exe = facts.exe.clone();

        a.readable = true;
        // Identity, on the record itself since issue 20. The title is `Some` even when
        // it is empty: an application with no caption *has* a title, and only the
        // difference between "empty" and "unread" makes a negation safe.
        a.identity = Identity {
            class: class_name(hwnd),
            exe,
            title: Some(title(hwnd)),
        };
        // DWM's stand-in for a window whose application stopped answering: it covers the
        // real one until the program wakes, takes no placement (every write fails) and is
        // not the user's window - the real one stays managed underneath (audit F-LIFE-2).
        if is_hung_ghost(a.identity.class.as_deref(), a.identity.exe.as_deref()) {
            a.is_shell_window = true;
        }
        a
    }

    /// What costs next to nothing to ask of a window (0.3 us; its rectangle alone is 3): the same twice
    /// running, and the window is most likely what it was. Its title, its cloak and its place are not in it.
    pub fn glance(&mut self, hwnd: HWND) -> Glance {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            // Its process has a window left ([`Reader::begin_rescan`]).
            self.read.insert(pid);
            Glance {
                pid,
                style: GetWindowLongPtrW(hwnd, GWL_STYLE),
                ex_style: GetWindowLongPtrW(hwnd, GWL_EXSTYLE),
                owner: GetWindow(hwnd, GW_OWNER).map_or(0, |o| o.0 as isize),
            }
        }
    }

    fn unreadable(&self, hwnd: HWND, mut a: WindowAttrs) -> WindowAttrs {
        a.readable = false;
        a.identity.class = class_name(hwnd);
        a
    }

    fn process_facts(&mut self, pid: u32) -> &ProcessFacts {
        self.read.insert(pid);
        self.processes.entry(pid).or_insert_with(|| {
            let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
            match handle {
                // Kept open: it is what pins the PID (see `ProcessFacts`).
                Ok(h) => ProcessFacts {
                    elevated: process_elevated(h).unwrap_or(false),
                    exe: process_exe(h),
                    handle: Some(h),
                },
                // Measured on 512 windows: OpenProcess never failed. If it ever does,
                // "not elevated" is the safe reading - the reactive strike path still
                // catches a window we cannot actually move.
                Err(_) => ProcessFacts {
                    elevated: false,
                    exe: None,
                    handle: None,
                },
            }
        })
    }
}

fn window_long(hwnd: HWND, index: i32) -> Option<isize> {
    unsafe {
        SetLastError(WIN32_ERROR(0));
        let v = GetWindowLongPtrW(hwnd, windows::Win32::UI::WindowsAndMessaging::WINDOW_LONG_PTR_INDEX(index));
        if v == 0 && GetLastError().0 != 0 {
            None
        } else {
            Some(v)
        }
    }
}

fn process_elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut TOKEN_ELEVATION as *mut core::ffi::c_void),
            core::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        );
        let _ = CloseHandle(token);
        ok.ok()?;
        Some(elevation.TokenIsElevated != 0)
    }
}

/// The **full image path**, not the file name: two programs of the same name in two
/// directories are two programs, and `exe-ends-with "chrome.exe"` is how a rule asks
/// for the short form (issue 20).
fn process_exe(process: HANDLE) -> Option<String> {
    let mut buf = [0u16; 512];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    ok.ok()?;
    Some(wide_to_string(&buf[..len as usize]))
}

/// **Does the window's thread answer?** A synchronous `SetWindowPos` / `DeferWindowPos` /
/// `SetWindowPlacement` on another process's window waits for that thread with no timeout,
/// so one hung application froze the whole manager (audit F-P0-1, reproduced live: a hung
/// window placed at startup stopped the pump for good - no chord, no reload, no exit). A
/// `WM_NULL` round trip bounded at 100 ms says whether a synchronous call is safe;
/// `SMTO_ABORTIFHUNG` returns at once for a thread Windows already knows is hung.
pub fn answers(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_NULL};
    let mut result = 0usize;
    unsafe { SendMessageTimeoutW(hwnd, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 100, Some(&mut result)) }.0 != 0
}

/// DWM's "Ghost" window: the frozen copy Windows shows in place of a hung application's
/// window (title "... (Not Responding)"), owned by `dwm.exe`.
fn is_hung_ghost(class: Option<&str>, exe: Option<&str>) -> bool {
    class == Some("Ghost") && exe.is_some_and(|e| e.to_ascii_lowercase().ends_with(r"\dwm.exe"))
}

#[cfg(test)]
mod ghost_tests {
    use super::is_hung_ghost;

    #[test]
    fn only_dwm_s_ghost_class_is_the_hung_window_stand_in() {
        assert!(is_hung_ghost(Some("Ghost"), Some(r"C:\Windows\System32\dwm.exe")));
        assert!(is_hung_ghost(Some("Ghost"), Some(r"C:\WINDOWS\system32\DWM.EXE")));
        assert!(!is_hung_ghost(Some("Ghost"), Some(r"D:\Games\ghost.exe")), "an app's own class named Ghost");
        assert!(!is_hung_ghost(Some("Ghostly"), Some(r"C:\Windows\System32\dwm.exe")));
        assert!(!is_hung_ghost(Some("Ghost"), None), "an unreadable exe is not a guess");
    }
}
