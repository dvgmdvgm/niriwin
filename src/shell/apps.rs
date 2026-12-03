//! **The launcher's programs** (`.scratch/caelestia-shell/research-windows-shell.md` §4): the
//! shell's AppsFolder (Start's "All apps": packaged apps and Start-menu shortcuts), their
//! icons, launching one, and how often each was launched (`.\data\launcher.toml`).
//!
//! Everything COM runs on one worker thread (STA, started on first use); the functions here
//! only queue work and read what it left. `set_wake` names a function the worker calls when
//! the list or an icon arrives.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock};

use windows::core::{w, Interface, HSTRING, PWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItemImageFactory,
    SHCreateItemFromParsingName, SHGetKnownFolderItem, ShellExecuteExW, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI,
    SHELLEXECUTEINFOW, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::model::launcher::App;
use crate::shell::log;

/// `(width, height, premultiplied BGRA)`.
pub type Icon = (u32, u32, Arc<Vec<u8>>);

const FILE: &str = "launcher.toml";

#[derive(Default)]
struct State {
    apps: Arc<Vec<App>>,
    generation: u64,
    /// `None`: asked for and not (or never) delivered - asked once only.
    icons: HashMap<(String, u32), Option<Icon>>,
    counts: HashMap<String, u32>,
    wake: Option<fn()>,
}

static STATE: LazyLock<Mutex<State>> =
    LazyLock::new(|| Mutex::new(State { counts: read_counts(), ..Default::default() }));

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

enum Job {
    Refresh,
    Icon(String, u32),
    Launch(String),
}

fn send(job: Job) {
    static WORKER: OnceLock<Sender<Job>> = OnceLock::new();
    let tx = WORKER.get_or_init(|| {
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("apps".into())
            .spawn(move || {
                // MTA, not STA: a single-threaded apartment must pump messages, and this
                // loop never does - any broadcast *sent* to its hidden COM window would wait
                // on it for ever (the frame's pump hung on exactly that, 2026-11-18).
                let _ = unsafe { CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
                // The enumerated items, kept for their icons: an id re-parsed is a second lookup.
                let mut items: HashMap<String, IShellItem> = HashMap::new();
                for job in rx {
                    match job {
                        Job::Refresh => {
                            let found = enumerate();
                            let apps: Vec<App> = found
                                .iter()
                                .map(|(id, name, _)| App { id: id.clone(), name: name.clone(), detail: String::new() })
                                .collect();
                            items = found.into_iter().map(|(id, _, item)| (id, item)).collect();
                            let wake = {
                                let mut s = state();
                                s.apps = Arc::new(apps);
                                s.generation += 1;
                                s.wake
                            };
                            wake.map(|f| f());
                        }
                        Job::Icon(id, px) => {
                            let got = icon_of(&id, items.get(&id), px);
                            let wake = {
                                let mut s = state();
                                s.icons.insert((id, px), got.map(|(w, h, b)| (w, h, Arc::new(b))));
                                s.wake
                            };
                            wake.map(|f| f());
                        }
                        Job::Launch(id) => {
                            if !run(&id) {
                                let name = state().apps.iter().find(|a| a.id == id).map(|a| a.name.clone()).unwrap_or(id.clone());
                                crate::shell::frame::notifs::push("NiriWin".into(), format!("{name} did not start"), "Windows refused to open it.".into());
                            }
                            let counts = state().counts.clone();
                            write_counts(&counts);
                        }
                    }
                }
            })
            .expect("spawn the apps worker");
        tx
    });
    let _ = tx.send(job);
}

/// Re-enumerates the installed programs in the background; [`generation`] steps when done.
pub fn refresh() {
    send(Job::Refresh);
}

/// The programs of the last finished [`refresh`] (empty before the first).
pub fn apps() -> Arc<Vec<App>> {
    state().apps.clone()
}

/// How many refreshes have finished; a change means [`apps`] changed.
pub fn generation() -> u64 {
    state().generation
}

/// The icon of `id` at about `px` pixels a side. `None` until fetched; the first call asks.
pub fn icon(id: &str, px: u32) -> Option<Icon> {
    let mut s = state();
    let key = (id.to_string(), px);
    if let Some(got) = s.icons.get(&key) {
        return got.clone();
    }
    s.icons.insert(key, None);
    drop(s);
    send(Job::Icon(id.to_string(), px));
    None
}

/// Starts `id` and counts the launch (saved to `.\data\launcher.toml`).
pub fn launch(id: &str) {
    *state().counts.entry(id.to_string()).or_insert(0) += 1;
    send(Job::Launch(id.to_string()));
}

/// Launches per program id.
pub fn counts() -> HashMap<String, u32> {
    state().counts.clone()
}

/// Called on the worker thread whenever the list or an icon arrives.
pub fn set_wake(f: fn()) {
    state().wake = Some(f);
}

// ------------------------------------------------------------------ the worker's COM

fn name(item: &IShellItem, kind: SIGDN) -> Option<String> {
    unsafe {
        let p: PWSTR = item.GetDisplayName(kind).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    }
}

fn enumerate() -> Vec<(String, String, IShellItem)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(folder) = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None) else {
            return out;
        };
        let Ok(list) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems) else {
            return out;
        };
        loop {
            let mut one = [None];
            let mut got = 0;
            if list.Next(&mut one, Some(&mut got)).is_err() || got == 0 {
                break;
            }
            let Some(item) = one[0].take() else { break };
            if let (Some(id), Some(n)) = (name(&item, SIGDN_PARENTRELATIVEPARSING), name(&item, SIGDN_NORMALDISPLAY)) {
                out.push((id, n, item));
            }
        }
    }
    out
}

fn icon_of(id: &str, item: Option<&IShellItem>, px: u32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let factory: IShellItemImageFactory = match item {
            Some(i) => i.cast().ok()?,
            None => SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None).ok()?,
        };
        let bitmap = factory.GetImage(SIZE { cx: px as i32, cy: px as i32 }, SIIGBF_ICONONLY).ok()?;
        let out = pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        out
    }
}

/// A 32-bit bitmap's pixels, top-down BGRA (as `thumbnail.rs` reads them, without the swap).
/// Premultiplied on the way out; a bitmap without alpha comes back opaque.
fn pixels(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut info = BITMAP::default();
        let got = GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut c_void));
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        if got == 0 || w <= 0 || h <= 0 {
            return None;
        }
        let mut px = vec![0u8; w as usize * h as usize * 4];
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = GetDC(None);
        let lines = GetDIBits(dc, bitmap, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if lines == 0 {
            return None;
        }
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            px.chunks_exact_mut(4).for_each(|p| p[3] = 0xFF);
        }
        // Measured (`examples/apps_probe.rs`): `SIIGBF_ICONONLY` hands back straight alpha.
        for p in px.chunks_exact_mut(4) {
            let a = p[3] as u32;
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
        Some((w as u32, h as u32, px))
    }
}

fn run(id: &str) -> bool {
    let file = HSTRING::from(format!("shell:AppsFolder\\{id}"));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.is_ok()
}

// ------------------------------------------------------------------ launch counts

fn read_counts() -> HashMap<String, u32> {
    let text = std::fs::read_to_string(log::data_dir().join(FILE)).unwrap_or_default();
    let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
        return HashMap::new();
    };
    let Some(t) = doc.get("launches").and_then(|t| t.as_table_like()) else {
        return HashMap::new();
    };
    t.iter()
        .filter_map(|(k, v)| Some((k.to_string(), u32::try_from(v.as_integer()?).ok()?)))
        .collect()
}

/// Rewrites `[launches]` in place, keeping anything else a person put in the file.
fn write_counts(counts: &HashMap<String, u32>) {
    let path = log::data_dir().join(FILE);
    let mut doc = std::fs::read_to_string(&path)
        .ok()
        .and_then(|t| t.parse::<toml_edit::DocumentMut>().ok())
        .unwrap_or_default();
    let mut table = toml_edit::Table::new();
    let mut ids: Vec<_> = counts.iter().collect();
    ids.sort();
    for (id, n) in ids {
        table.insert(id, toml_edit::value(*n as i64));
    }
    doc["launches"] = toml_edit::Item::Table(table);
    let _ = std::fs::write(path, doc.to_string());
}
