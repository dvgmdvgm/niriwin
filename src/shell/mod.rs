//! The thin imperative shell: Win32 in, Win32 out, no decisions.
//!
//! Adding a module is a one-line append.

pub mod apps;
pub mod backdrop;
pub mod appbars;
pub mod bar;
pub mod bar_data;
pub mod bar_panel;
pub mod bar_drop;
pub mod brightness;
pub mod carry;
pub mod clipboard;
pub mod chord_sheet;
pub mod config_io;
pub mod config_ui;
pub mod corner_flash;
pub mod corners;
pub mod curtain;
pub mod desktop;
pub mod frame;
pub mod gpu;
pub mod icon_font;
pub mod icons;
pub mod keyboard;
pub mod keytips;
pub mod levels;
pub mod lifecycle;
pub mod media_art;
pub mod mock;
pub mod log;
pub mod monitors;
pub mod motion;
pub mod mouse;
pub mod observe;
pub mod overlay;
pub mod overview_scene;
pub mod overview_ui;
pub mod paint;
pub mod picker;
pub mod picture;
pub mod place;
pub mod pump;
pub mod seam;
pub mod shelf_panel;
pub mod sources;
pub mod thumbnail;
pub mod single_instance;
pub mod tab_strip;
pub mod taskbar;
pub mod task_menu;
pub mod task_windows;
pub mod tasks;
pub mod tray;
pub mod tray_host;
pub mod tray_menu;
pub mod ui_thread;
pub mod watchdog;
pub mod widgets;
pub mod win;
pub mod zorder;
pub mod osd_hook;
pub mod sysinfo;
pub mod visualiser;

/// **The shell's one "is anything moving" answer** for the bar and the frame together;
/// the render loop adds its own tenants (curtain, overview) to it.
pub fn moving() -> bool {
    widgets::preset::animating() || frame::animating()
}
