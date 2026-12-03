//! **The Shell page's monitor mock**: the draft config's bands and widgets drawn offscreen by the
//! shell's own painter ([`crate::shell::frame::paint_draft`]) over the user's wallpaper. The picture
//! is made on the render thread ([`crate::shell::curtain::mock`]) and shown by the configurator
//! as an image; nothing here imitates the painter.

use crate::model::bar::{pill, BarSnapshot};
use crate::model::config::Config;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::Motion;
use crate::model::shell_config::ShellSettings;
use crate::shell::paint::Kit;

/// The monitor id the mock is drawn on: no real monitor has it.
pub const MOCK_MONITOR: MonitorId = MonitorId(u64::MAX);

/// Which picture of the configurator a request is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// The Shell page's monitor mock.
    Shell,
    /// The inspector's preview of the selected widget in its edge's form.
    Widget,
    /// The Style card's strip of the bar.
    Strip,
}

/// What to draw: the draft, its shell settings as the page shows them (the monitor filter applied),
/// the picture's size in pixels and the wallpaper at that size, if there is one.
pub struct Request {
    pub target: Target,
    pub config: Config,
    pub shell: ShellSettings,
    pub w: u32,
    pub h: u32,
    /// The monitor's width in logical pixels: the picture is drawn at `w / monitor_w` of it.
    pub monitor_w: u32,
    pub wallpaper: Option<(u32, u32, Vec<u8>)>,
    /// The pointer on the picture, in its pixels: the widget under it opens its drawer.
    pub hover: Option<(f32, f32)>,
    /// Milliseconds into that opening; `f64::MAX` shows the drawer at rest (reduced motion).
    pub ms: f64,
}

/// Premultiplied BGRA rows of `w * 4` bytes.
pub fn paint(kit: &Kit, r: &Request) -> Result<Vec<u8>, String> {
    paint_at(kit, r).map(|(px, _)| px)
}

/// [`paint`], and the rectangle of the drawer that is out (the picture's pixels).
pub fn paint_at(kit: &Kit, r: &Request) -> Result<(Vec<u8>, Option<crate::model::frame::Box2>), String> {
    let monitor = MOCK_MONITOR;
    let app = || Some("System32\\notepad.exe".to_string());
    let sample = BarSnapshot {
        monitor,
        pills: vec![
            pill("1".into(), false, &[(WindowId(1), vec![app()])]),
            pill("2".into(), true, &[(WindowId(2), vec![app()]), (WindowId(3), vec![app()])]),
            pill("3".into(), false, &[]),
        ],
        floats: vec![],
        sunken: false,
        zones: vec![],
        shelf: None,
        motion: Motion::Workspace { dy: 0.0 },
    };
    let scale = r.w as f32 / r.monitor_w.max(1) as f32;
    let mut drawer = None;
    let px = crate::shell::bar::with_draft(&r.config, &r.shell, sample, || {
        kit.offscreen(r.w, r.h, |kit| {
            // shortcut: one cache key, so a changed wallpaper shows after a restart; upgrade with the file's stamp.
            match &r.wallpaper {
                Some((w, h, px)) => kit.image([0.0, 0.0, r.w as f32, r.h as f32], None, 1.0, "mock-wallpaper", *w as i32, *h as i32, px),
                None => kit.fill_rect(0.0, 0.0, r.w as f32, r.h as f32, 0x1C2036, 1.0),
            }
            drawer = crate::shell::frame::paint_draft(kit, r.shell.clone(), r.w as i32, r.h as i32, scale, r.hover, r.ms);
        })
    })?;
    Ok((px, drawer))
}
