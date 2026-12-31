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
    /// The pointer on the picture, in its pixels: the widget under it is outlined, nothing opens.
    pub outline: Option<(f32, f32)>,
    /// What is drawn open, at rest: the selected drawer or the selected widget's panel.
    pub show_open: Option<ShowOpen>,
}

/// The edit target drawn open in the preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShowOpen {
    /// A widget's panel: its index in the flat widget list.
    Widget(usize),
    /// A fixed drawer: its index in [`crate::model::shell_config::DRAWERS_KINDS`].
    Drawer(usize),
}

/// A widget as the painter laid it out: its edge, its place in that edge's list and its box (the picture's pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MockHit {
    pub side: crate::model::shell_config::Side,
    pub index: usize,
    pub at: crate::model::frame::Box2,
}

/// Premultiplied BGRA rows of `w * 4` bytes.
pub fn paint(kit: &Kit, r: &Request) -> Result<Vec<u8>, String> {
    paint_at(kit, r).map(|(px, _)| px)
}

/// [`paint`], and the widgets' boxes: what the configurator's hit areas are made of.
pub fn paint_hits(kit: &Kit, r: &Request) -> Result<(Vec<u8>, Vec<MockHit>), String> {
    paint_all(kit, r).map(|(px, _, hits)| (px, hits))
}

/// [`paint`], and the rectangle of the drawer that is out (the picture's pixels).
pub fn paint_at(kit: &Kit, r: &Request) -> Result<(Vec<u8>, Option<crate::model::frame::Box2>), String> {
    paint_all(kit, r).map(|(px, drawer, _)| (px, drawer))
}

fn paint_all(kit: &Kit, r: &Request) -> Result<(Vec<u8>, Option<crate::model::frame::Box2>, Vec<MockHit>), String> {
    let monitor = MOCK_MONITOR;
    let app = || Some("System32\\notepad.exe".to_string());
    let sample = BarSnapshot {
        monitor,
        pills: vec![
            pill("1 \u{b7} web".into(), false, &[(WindowId(1), vec![app()])]),
            pill("2 \u{b7} code".into(), true, &[(WindowId(2), vec![app()]), (WindowId(3), vec![app()])]),
            pill("3".into(), false, &[]),
        ],
        // Something of everything: a widget that waits for something on the desktop is still to be seen here.
        floats: vec![(WindowId(4), app())],
        sunken: false,
        tasks: Default::default(),
        zones: vec![],
        shelf: Some(crate::model::bar::ShelfView { at: crate::model::config::ShelfButton::Right, count: 2 }),
        motion: Motion::Workspace { dy: 0.0 },
    };
    let scale = r.w as f32 / r.monitor_w.max(1) as f32;
    let (mut drawer, mut hits) = (None, Vec::new());
    let px = crate::shell::bar::with_draft(&r.config, &r.shell, sample, || {
        kit.offscreen(r.w, r.h, |kit| {
            // shortcut: one cache key, so a changed wallpaper shows after a restart; upgrade with the file's stamp.
            match &r.wallpaper {
                Some((w, h, px)) => kit.image([0.0, 0.0, r.w as f32, r.h as f32], None, 1.0, "mock-wallpaper", *w as i32, *h as i32, px),
                None => kit.fill_rect(0.0, 0.0, r.w as f32, r.h as f32, 0x1C2036, 1.0),
            }
            (drawer, hits) = crate::shell::frame::paint_draft(kit, r.config.frame.skin, r.target == Target::Shell, r.shell.clone(), r.w as i32, r.h as i32, scale, r.outline, r.show_open);
        })
    })?;
    Ok((px, drawer, hits))
}
