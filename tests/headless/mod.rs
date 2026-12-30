//! **Every test process runs on a desktop nobody sees.** Before `main`, the process cargo
//! started creates a private desktop, runs itself again there and only waits: windows, focus,
//! cursor and synthetic input of the tests stay on that desktop, never on the person's.
//!
//! Included by each test binary (`tests/main.rs`, `tests/carry_out.rs`, `src/lib.rs` under
//! `cfg(test)`); a new `[[test]]` must declare it too.
//! What a desktop does not hold - volume, microphone, monitor brightness - the waiting process
//! reads before the tests and puts back after them, whatever way they ended.
//! shortcut: no restore if the waiting process itself is killed; a file would survive that.
//! `NIRIWIN_TEST_DESKTOP=live` runs on the real desktop, for `keytip_live`.

use std::ffi::c_void;
use std::mem::size_of;

use windows::core::{BOOL, PWSTR};
use niriwin::shell::sources;
use windows::Win32::Devices::Display::SetMonitorBrightness;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateProcessW, ExitProcess, GetExitCodeProcess, ResumeThread, TerminateProcess, WaitForSingleObject, CREATE_SUSPENDED,
    INFINITE, PROCESS_INFORMATION, STARTUPINFOW,
};

const DESKTOP: &str = "NIRIWIN_TEST_DESKTOP";

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateDesktopW(name: *const u16, device: *const u16, mode: *const c_void, flags: u32, access: u32, attributes: *const c_void) -> isize;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> HANDLE;
    fn SetInformationJobObject(job: HANDLE, class: i32, info: *const c_void, len: u32) -> BOOL;
    fn AssignProcessToJobObject(job: HANDLE, process: HANDLE) -> BOOL;
    fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> BOOL>, add: BOOL) -> BOOL;
    fn GetCommandLineW() -> *mut u16;
}

/// The CRT runs this before `main`, so libtest starts only in the process on the private desktop.
#[used]
#[link_section = ".CRT$XCU"]
static BEFORE_MAIN: extern "C" fn() = before_main;

extern "C" fn before_main() {
    if std::env::var_os(DESKTOP).is_none() {
        let machine = Machine::read();
        // What the tests leave in %TEMP% goes with them.
        let temp = std::env::temp_dir().join(format!("niriwin-tests-{}", std::process::id()));
        if std::fs::create_dir_all(&temp).is_ok() {
            std::env::set_var("TEMP", &temp);
            std::env::set_var("TMP", &temp);
        }
        let code = run_on_private_desktop();
        let _ = std::fs::remove_dir_all(&temp);
        machine.put_back();
        unsafe { ExitProcess(code) }
    }
}

/// The machine's state the tests could reach from any desktop.
struct Machine {
    /// Output and microphone: level 0..1 and mute.
    sound: [Option<(f32, bool)>; 2],
    /// Each physical monitor in enumeration order, where it answers DDC/CI.
    brightness: Vec<Option<u32>>,
}

impl Machine {
    fn read() -> Machine {
        sources::thread_init();
        let sound = [false, true].map(|capture| unsafe {
            let v = sources::endpoint_volume(capture)?;
            Some((v.GetMasterVolumeLevelScalar().ok()?, v.GetMute().ok()?.as_bool()))
        });
        let mut brightness = Vec::new();
        sources::each_physical(|h| {
            brightness.push(sources::ddc_range(h).map(|(_, now, _)| now));
            true
        });
        Machine { sound, brightness }
    }

    /// Writes only what differs.
    fn put_back(&self) {
        let now = Machine::read();
        for (i, capture) in [false, true].into_iter().enumerate() {
            let (Some((level, mute)), true) = (self.sound[i], self.sound[i] != now.sound[i]) else { continue };
            let Some(v) = sources::endpoint_volume(capture) else { continue };
            eprintln!("headless: sound put back: {:?} -> {:?}", now.sound[i], self.sound[i]);
            unsafe {
                let _ = v.SetMasterVolumeLevelScalar(level, std::ptr::null());
                let _ = v.SetMute(mute, std::ptr::null());
            }
        }
        // A monitor plugged in or out meanwhile: the order no longer names the same ones.
        if self.brightness.len() != now.brightness.len() || self.brightness == now.brightness {
            return;
        }
        eprintln!("headless: brightness put back: {:?} -> {:?}", now.brightness, self.brightness);
        let mut i = 0;
        sources::each_physical(|h| {
            if let (Some(was), true) = (self.brightness[i], self.brightness[i] != now.brightness[i]) {
                unsafe { SetMonitorBrightness(h, was) };
            }
            i += 1;
            i < self.brightness.len()
        });
    }
}

/// Ctrl+C ends the tests, not the process that has yet to put the state back.
unsafe extern "system" fn outlive_ctrl_c(_: u32) -> BOOL {
    true.into()
}

fn run_on_private_desktop() -> u32 {
    let name = format!("niriwin-tests-{}", std::process::id());
    let mut wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    std::env::set_var(DESKTOP, &name);
    unsafe {
        const GENERIC_ALL: u32 = 0x1000_0000;
        if CreateDesktopW(wide.as_ptr(), std::ptr::null(), std::ptr::null(), 0, GENERIC_ALL, std::ptr::null()) == 0 {
            eprintln!("headless: no private desktop: {}", std::io::Error::last_os_error());
            return 1;
        }
        // The tests die with this process, also when it is killed.
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        // JOBOBJECT_EXTENDED_LIMIT_INFORMATION (class 9), LimitFlags = KILL_ON_JOB_CLOSE.
        let mut limits = [0u64; 18];
        limits[2] = 0x2000;
        // JOBOBJECT_BASIC_UI_RESTRICTIONS (class 4): the clipboard, SystemParametersInfo, display
        // settings and the end of the session are shared by all desktops - refused by the system.
        const UI_LIMITS: u32 = 0x2 | 0x4 | 0x8 | 0x10 | 0x80;
        if !SetInformationJobObject(job, 9, limits.as_ptr().cast(), size_of::<[u64; 18]>() as u32).as_bool()
            || !SetInformationJobObject(job, 4, (&UI_LIMITS as *const u32).cast(), 4).as_bool()
        {
            eprintln!("headless: no job limits: {}", std::io::Error::last_os_error());
            return 1;
        }

        let _ = SetConsoleCtrlHandler(Some(outlive_ctrl_c), true.into());
        // No STARTF_USESTDHANDLES: a console child inherits this process's own.
        let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: PWSTR(wide.as_mut_ptr()), ..Default::default() };
        let mut child = PROCESS_INFORMATION::default();
        if let Err(e) = CreateProcessW(None, Some(PWSTR(GetCommandLineW())), None, None, true, CREATE_SUSPENDED, None, None, &start, &mut child) {
            eprintln!("headless: the tests did not start: {e}");
            return 1;
        }
        if !AssignProcessToJobObject(job, child.hProcess).as_bool() {
            eprintln!("headless: job: {}", std::io::Error::last_os_error());
            let _ = TerminateProcess(child.hProcess, 1);
            return 1;
        }
        ResumeThread(child.hThread);
        let mut code = 1;
        if WaitForSingleObject(child.hProcess, INFINITE) == WAIT_OBJECT_0 {
            let _ = GetExitCodeProcess(child.hProcess, &mut code);
        }
        code
    }
}

#[test]
fn the_tests_cannot_reach_the_persons_cursor() {
    use windows::Win32::UI::WindowsAndMessaging::SetCursorPos;
    if std::env::var(DESKTOP).is_ok_and(|v| v == "live") {
        return;
    }
    assert!(unsafe { SetCursorPos(0, 0) }.is_err(), "this process is on the desktop the person uses");
}
