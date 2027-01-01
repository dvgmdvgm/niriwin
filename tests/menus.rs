//! **Every menu of the program is of one make** (ADR 0026): nobody opens a native one, every row of ours has an
//! icon that can be drawn, and every skin draws them all.

use std::path::Path;

use niriwin::model::menu::{Face, Key, Menu, Open, Row};
use niriwin::model::skin::SKINS;
use niriwin::shell::bar_data::Data;
use niriwin::shell::frame::glyphs;
use niriwin::shell::{task_menu, tray};

/// What makes a native menu. The tray menus of other programs are only read (`tray_menu.rs`).
const NATIVE: [&str; 5] = ["TrackPopupMenu", "CreatePopupMenu", "CreateMenu", "AppendMenu", "ContextMenuArea"];

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs" || x == "slint") {
            out.push(p);
        }
    }
}

#[test]
fn nobody_opens_a_native_menu() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    ["src", "ui"].iter().for_each(|d| sources(&root.join(d), &mut files));
    assert!(files.len() > 100);
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for n in NATIVE {
            assert!(!text.contains(n), "{}: `{n}` - a menu goes through shell::menu::open, so it wears the skin", f.display());
        }
    }
}

fn icons_of<A>(m: &Menu<A>) {
    if let Face::Icon(i) = m.face {
        assert!(glyphs::known(i), "{i}");
    }
    for r in &m.rows {
        let (icon, label) = match r {
            Row::Act { icon, label, .. } | Row::Level { icon, label, .. } | Row::Pick { icon, label, .. } => (icon, label),
            Row::More { icon, label, menu, .. } => {
                icons_of(menu);
                (icon, label)
            }
            Row::Rule => continue,
        };
        assert!(glyphs::known(icon), "«{label}» has no icon that can be drawn: `{icon}`");
        if let Row::Pick { cells, .. } = r {
            cells.iter().for_each(|c| assert!(!c.text.is_empty() || glyphs::known(c.icon), "«{label}», {}", c.name));
        }
    }
}

fn data() -> Data {
    Data { volume: Some((40, false)), brightness: Some(Some(70)), dnd: Some(true), ..Default::default() }
}

#[test]
fn every_row_has_an_icon_that_can_be_drawn() {
    use niriwin::model::ids::WindowId;
    use niriwin::model::tasks::{menu, Program, Settings, Task, TaskWindow, Tool};
    let window = |id, minimized| TaskWindow { id: WindowId(id), title: "w".into(), minimized, managed: true };
    let p = Program { voice: Some((30, true)), outputs: vec![("a".into(), "A".into()), ("b".into(), "B".into())], ..Default::default() };
    let labels: Vec<String> = (1..=10).map(|n| n.to_string()).collect();
    for windows in [vec![], vec![window(1, true)], vec![window(1, false), window(2, false)]] {
        for pinned in [false, true] {
            let t = Task { exe: Some("C:\\a.exe".into()), windows: windows.clone(), focused: false, current: true, pinned };
            icons_of(&menu(&t, &Settings::default(), &p, &labels, Some(0)));
        }
    }
    Tool::ALL.iter().for_each(|t| assert!(glyphs::known(t.icon()), "{t:?}"));
    icons_of(&task_menu::desk_menu(&data(), true, Some("Clock")));
    icons_of(&tray::menu(true));
    // What is guessed for a program's own words too.
    for w in ["Exit", "Settings", "Update", "About", "Mute", "Volume", "Notifications", "Pause", "Play", "Account", "Folder", "Download", "Log", "Search", "Screenshot", "Open"] {
        assert!(glyphs::known(niriwin::model::menu::icon_for_words(w)), "{w}");
    }
}

/// Drawn, and not a rectangle of nothing: the body is opaque, the pointed row differs from the one at rest.
#[test]
fn every_skin_draws_a_menu_of_its_own() {
    use niriwin::model::config::Config;
    use niriwin::shell::{bar, menu, gpu::Gpu, icon_font};
    let _one = crate::PROGRAM.lock().unwrap_or_else(|e| e.into_inner());
    icon_font::resolve().expect("an icon font");
    let gpu = Gpu::create(&std::env::temp_dir()).expect("a hardware device");
    let (w, h) = (420u32, 520u32);
    let mut seen: Vec<Vec<u8>> = Vec::new();
    for k in SKINS {
        let mut cfg = Config::default();
        cfg.frame.skin = k;
        bar::configure(&cfg);
        let m = task_menu::desk_menu(&data(), false, None);
        let shot = |nav: &Open| gpu.kit.offscreen(w, h, |kit| { menu::paint_still(kit, &m, nav, (40.0, 40.0), None, 1.0); }).expect("a frame");
        let rest = shot(&Open::default());
        let mut nav = Open::default();
        // The first row that has the mark, past the sliders.
        (0..3).for_each(|_| { nav.key(&m, Key::Down); });
        let at = |px: &[u8], x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
        assert!(at(&rest, 200, 200) > 200, "{k:?}: a body");
        assert_eq!(at(&rest, 2, 2), 0, "{k:?}: nothing beside it");
        assert_ne!(rest, shot(&nav), "{k:?}: what is pointed at shows");
        assert!(!seen.contains(&rest), "{k:?} looks like another");
        seen.push(rest);
    }
    bar::configure(&Config::default());
}

/// A tray program for the test: a left click opens its native menu (`MENU`) or nothing.
mod program {
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;

    pub const CLICK: u32 = WM_APP + 1;
    pub static MENU: AtomicBool = AtomicBool::new(true);

    unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if msg == CLICK && MENU.load(Ordering::SeqCst) {
            unsafe {
                let m = CreatePopupMenu().unwrap();
                AppendMenuW(m, MF_STRING, 1, w!("&Record\tF9")).unwrap();
                AppendMenuW(m, MF_SEPARATOR, 0, None).unwrap();
                AppendMenuW(m, MF_STRING | MF_CHECKED, 2, w!("Repeat")).unwrap();
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let _ = SetForegroundWindow(h);
                let _ = TrackPopupMenu(m, TPM_RETURNCMD, p.x, p.y, None, h, None);
                let _ = DestroyMenu(m);
            }
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(h, msg, w, l) }
    }

    /// Its window, on a thread of its own that pumps until the test process ends.
    pub fn start() -> isize {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("NiriWinTestTray"), ..Default::default() });
            let h = CreateWindowExW(WS_EX_TOOLWINDOW, w!("NiriWinTestTray"), w!(""), WS_POPUP, 0, 0, 1, 1, None, None, None, None).unwrap();
            tx.send(h.0 as isize).unwrap();
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        });
        rx.recv().unwrap()
    }
}

#[test]
fn the_menu_a_left_click_opens_is_read_and_a_click_that_opens_none_is_left_alone() {
    use std::sync::atomic::Ordering;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::SendNotifyMessageW;
    let h = HWND(program::start() as *mut _);
    let click = || unsafe { SendNotifyMessageW(h, program::CLICK, WPARAM(0), LPARAM(0)).unwrap() };
    // Twice: the first was put away, or the second could not open.
    for _ in 0..2 {
        let list = niriwin::shell::tray_menu::left_menu(h, click).expect("its menu");
        assert_eq!(list.iter().map(|i| (i.text.as_str(), i.checked, i.separator)).collect::<Vec<_>>(), [("Record", false, false), ("", false, true), ("Repeat", true, false)]);
    }
    program::MENU.store(false, Ordering::SeqCst);
    assert_eq!(niriwin::shell::tray_menu::left_menu(h, click), None);
}
