//! The one integration-test binary. Each `tests/<name>.rs` is a module here rather than a
//! binary of its own: every binary linked the whole crate and Slint, ~140 of them took
//! ~38 GB of `target/debug`. Run one file with `cargo test --test it <name>::`.
//!
//! All files now share one process and run on parallel threads, so state that is the
//! program's (statics in `src/shell`: the bar, the Frame, motion) is taken in turn through
//! [`PROGRAM`], not through a lock of each file's own.

use std::sync::Mutex;

/// Held by every test that reads or writes the shell's process-wide state.
pub static PROGRAM: Mutex<()> = Mutex::new(());

/// Files that are a binary of their own (`[[test]]` in `Cargo.toml`), not a module here.
/// `carry_out` runs an OLE drag, which hit-tests the desktop: beside the other files' windows
/// it would drag over them.
const OWN_BINARY: [&str; 1] = ["carry_out"];

/// A new `tests/*.rs` that is not declared below would silently never run.
#[test]
fn every_test_file_is_a_module() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let declared: Vec<&str> = include_str!("main.rs")
        .lines()
        .filter_map(|l| l.strip_prefix("mod ")?.strip_suffix(';'))
        .collect();
    let missing: Vec<String> = std::fs::read_dir(&here)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".rs").map(str::to_owned))
        .filter(|n| n != "main" && !declared.contains(&n.as_str()) && !OWN_BINARY.contains(&n.as_str()))
        .collect();
    assert!(missing.is_empty(), "declare these in tests/main.rs: {missing:?}");
}

mod headless;

mod action_verbs;
mod action_vocabulary;
mod animation;
mod appbars;
mod auto_hide;
mod auto_hide_frames;
mod bar_config;
mod bar_drawers;
mod bar_edges;
mod bar_frame_switch;
mod bar_snapshot;
mod bar_widgets;
mod brightness_schedule;
mod carry_handover;
mod chord_sheet;
mod clipboard_picture;
mod code_card;
mod colour;
mod column;
mod config;
mod config_ui;
mod config_ui_bar;
mod config_ui_bindings;
mod config_ui_hide_taskbar;
mod config_ui_inspector;
mod config_ui_keyboard;
mod config_ui_labels;
mod config_ui_previews_hold;
mod config_ui_rules;
mod config_ui_shelf_preview;
mod config_ui_shell;
mod config_ui_shell_drag;
mod config_ui_shell_hits;
mod config_ui_shell_mock;
mod config_ui_shell_previews;
mod config_ui_shell_trigger;
mod config_ui_shell_zones;
mod config_ui_strip_preview;
mod config_write;
mod configurator_live;
mod configurator_model;
mod configurator_rules;
mod configurator_seam;
mod content_drag_dwell;
mod content_drag_focus;
mod content_drag_overview;
mod corner_shape;
mod curtain;
mod decoration_hints;
mod default_win_scheme;
mod diagnostics;
mod drawer_triggers;
mod edge_zones;
mod edid;
mod external_activation;
mod floating;
mod floating_pinning;
mod focus_handoff;
mod frame_config;
mod frame_groups;
mod frame_sysdata;
mod gaps_margins;
mod geometry_height;
mod geometry_presence;
mod geometry_width;
mod ghost_windows;
mod handoff;
mod hold_focus;
mod hot_corner;
mod keyboard_actions;
mod keytip;
mod keytip_live;
mod launcher;
mod layer_icon;
mod layers;
mod layout_tiling;
mod media_pick;
mod menus;
mod native_desktop;
mod night_light;
mod one_motion;
mod one_runtime_path;
mod overview;
mod overview_canvas;
mod strip_ride;
mod overview_carry;
mod overview_characterise;
mod overview_column_thumbnail;
mod overview_float_carry;
mod overview_floats;
mod overview_scene;
mod overview_thumbnail;
mod panic_log;
mod park_side;
mod picker;
mod place_batch;
mod placement_automaton;
mod placement_episodes;
mod placement_slow_windows;
mod pointer_mouse;
mod predicate_dump;
mod release_mask;
mod rescue;
mod resync;
mod seam_vocabulary;
mod settings_table;
mod shelf_card;
mod shelf_drawer;
mod shelf_place;
mod shelf_thumbnail;
mod shell_config;
mod shell_drawers;
mod shell_golden;
mod shell_layout;
mod shell_overflow;
mod shell_palette;
mod shell_pointer;
mod shell_popouts;
mod shell_repaint;
mod shell_services;
mod shell_slots;
mod shell_widgets;
mod own_edges;
mod own_shells;
mod skin_frames;
mod skins;
mod sticky;
mod strip_axis;
mod strip_carry_drop;
mod strip_carry_float_cue;
mod strip_carry_sticky;
mod strip_rectangles;
mod tabbed;
mod task_drag;
mod task_menu;
mod tasks_fold;
mod tasks_live;
mod touch;
mod tray_place;
mod tray_widget;
mod tray_wire;
mod widget_edits;
mod widget_looks_edges;
mod widget_looks_homes;
mod widget_looks_old_files;
mod widget_looks_overrides;
mod widget_looks_review;
mod window_opacity;
mod window_opening;
mod window_rules;
mod workspaces;
