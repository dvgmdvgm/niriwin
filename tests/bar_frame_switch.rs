//! Switching layouts applied live never waits on itself (frame-fixes §5: switching the Frame off
//! once hung NiriWin on a lock taken twice).

use std::sync::mpsc::channel;
use std::time::Duration;

/// The tests share the frame's one global state; they take turns.
/// A turn is taken before a test's 20 s start: other modules hold it for long under the full run.
use crate::PROGRAM as TURN;

/// The Bar layout off and on, and to the Frame and back, applied live, never waits on itself
/// (no monitor has been read, so no window is made).
#[test]
fn the_bar_layout_switches_off_on_and_to_the_frame_without_hanging() {
    use niriwin::model::config::Config;
    let (tx, rx) = channel();
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    std::thread::spawn(move || {
        let bar = Config::parse("[shell]\nkind = \"bar\"\n");
        let off = Config::parse("[bar]\nenabled = false\n");
        let frame = Config::parse("[shell]\nkind = \"frame\"\n");
        for cfg in [&bar, &off, &bar, &frame, &bar] {
            niriwin::shell::bar::configure(cfg);
        }
        let _ = tx.send(());
    });
    assert!(rx.recv_timeout(Duration::from_secs(20)).is_ok(), "switching layouts never returned");
}

/// The first sync of the Bar layout's window pair (startup) never waits on itself: the catcher's
/// window procedure takes the frame state for every message, while `sync` holds it to open the pair.
#[test]
fn the_bar_layouts_first_window_pair_opens_without_hanging() {
    use niriwin::model::ids::MonitorId;
    use niriwin::shell::monitors::MonitorInfo;
    use windows::Win32::Foundation::RECT;
    let (tx, rx) = channel();
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    std::thread::spawn(move || {
        let r = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        let info = MonitorInfo { id: MonitorId(1), device: String::new(), bounds: r, work_area: r, dpi: 96, primary: true, key: None, label: None };
        niriwin::shell::frame::set_hosting(true);
        niriwin::shell::frame::sync(&[info]);
        niriwin::shell::frame::set_hosting(false);
        niriwin::shell::frame::sync(&[]);
        let _ = tx.send(());
    });
    assert!(rx.recv_timeout(Duration::from_secs(20)).is_ok(), "the first window pair never opened");
}

/// Keyboard, activate and mouse messages to the Bar layout's catcher while the frame state is
/// held (as `sync` and `configure` hold it) are answered without waiting for it.
#[test]
fn the_catcher_answers_keys_and_activation_while_the_state_is_held() {
    use niriwin::model::ids::MonitorId;
    use niriwin::shell::monitors::MonitorInfo;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_ACTIVATE, WM_CHAR, WM_KEYDOWN, WM_MOUSEMOVE};
    let (tx, rx) = channel();
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    std::thread::spawn(move || {
        let r = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        let info = MonitorInfo { id: MonitorId(2), device: String::new(), bounds: r, work_area: r, dpi: 96, primary: true, key: None, label: None };
        niriwin::shell::frame::set_hosting(true);
        niriwin::shell::frame::sync(&[info]);
        let catcher = niriwin::shell::frame::catcher_of(MonitorId(2)).expect("the pair opened");
        {
            let _held = niriwin::shell::frame::state();
            for msg in [WM_KEYDOWN, WM_CHAR, WM_ACTIVATE, WM_MOUSEMOVE] {
                unsafe { SendMessageW(HWND(catcher as *mut core::ffi::c_void), msg, Some(WPARAM(0)), Some(LPARAM(0))) };
            }
        }
        niriwin::shell::frame::set_hosting(false);
        niriwin::shell::frame::sync(&[]);
        let _ = tx.send(());
    });
    assert!(rx.recv_timeout(Duration::from_secs(20)).is_ok(), "a message to the catcher waited for the held state");
}

/// A rescan with no bar to give back (the Frame layout, or the bar off) leaves an open panel
/// alone: every window event's resync used to take it down a moment after its click.
#[test]
fn a_rescan_without_bars_leaves_an_open_panel_out() {
    use niriwin::model::drawers::Kind;
    use niriwin::model::ids::MonitorId;
    use niriwin::model::shell_config::Side;
    use niriwin::shell::monitors::MonitorInfo;
    use windows::Win32::Foundation::RECT;
    let (tx, rx) = channel();
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    std::thread::spawn(move || {
        let r = RECT { left: 0, top: 0, right: 800, bottom: 600 };
        let info = MonitorInfo { id: MonitorId(3), device: String::new(), bounds: r, work_area: r, dpi: 96, primary: true, key: None, label: None };
        niriwin::shell::bar::configure(&niriwin::model::config::Config::parse("[bar]\nenabled = false\n"));
        niriwin::shell::frame::set_hosting(true);
        niriwin::shell::frame::sync(&[info.clone()]);
        niriwin::shell::frame::open_widget_at(MonitorId(3), 0, Kind::Sysmon, Side::Top, niriwin::model::bar_widgets::Zone::Center, (400.0, 400.0), "", 0.0);
        niriwin::shell::bar::sync(&[info]);
        let kept = niriwin::shell::frame::widget_kind();
        niriwin::shell::frame::set_hosting(false);
        niriwin::shell::frame::sync(&[]);
        let _ = tx.send(kept);
    });
    let kept = rx.recv_timeout(Duration::from_secs(20)).expect("the rescan never returned");
    assert_eq!(kept, Some(Kind::Sysmon), "the rescan took the panel down");
}
