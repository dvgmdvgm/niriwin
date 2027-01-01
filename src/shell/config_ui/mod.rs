//! **The configurator's window, on Slint** (`configurator-port`): the glue between the
//! markup in `ui/configurator.slint` and the configurator seam in
//! [`crate::model::configurator`].
//!
//! Two halves, kept apart on purpose:
//!
//! * **The mapping** - [`show`] (snapshot -> properties) and [`wire`] (callbacks ->
//!   intents). Pure Slint, no Win32, no thread: this is what `tests/config_ui.rs` drives
//!   headless.
//! * **The thread** - the shared UI thread ([`ui_thread`]), started lazily by the first
//!   [`open`] (or by the shelf panel), never torn down; the window hides on close. Pump -> UI is [`publish`], which posts into the
//!   Slint event loop; UI -> pump is the intent queue [`drain`] empties, plus the pump's
//!   own doorbell ([`overlay::wake`]).
//!
//! The Win32 this file owns: `WM_ACTIVATE`, heard through a subclass of the window Slint
//! made - what [`keyboard::set_ours_foreground`] needs, so a chord typed into this window
//! stays with this window (ticket 03, *Verify first*); and the system colour picker and the
//! Windows accent colour behind the Appearance card (ticket 07).

include!(concat!(env!("OUT_DIR"), "/configurator.rs"));

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{CloseRequestResponse, Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, GENERIC_READ, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
use windows::Win32::Graphics::Gdi::{GetSysColor, MonitorFromPoint, COLOR_DESKTOP, MONITOR_DEFAULTTONULL};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone,
    WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, IsIconic, SetForegroundWindow, ShowWindow, SystemParametersInfoW, SPI_GETDESKWALLPAPER,
    SW_RESTORE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WA_INACTIVE, WM_ACTIVATE, WM_NCDESTROY,
};

use crate::model::config::{self, Config};
use crate::model::configurator::{Intent, Snapshot};
use crate::model::rule_editor::{self, CondOp, PickChoice, RuleEffect, LAYERS, OPERATORS};
use crate::model::rules::{self, Field, Op};
use crate::model::shell_config::Side;
pub use crate::shell::mock::Target;
use crate::model::settings::{self, ChipOp, Kind, PresetAxis, RecordOp, Row, Val, Value};
use crate::shell::{icon_font, icons, keyboard, log, overlay, ui_thread};

// ------------------------------------------------------------------------ the mapping

/// **Snapshot -> properties.** Everything the window shows comes through here.
pub fn show(ui: &ConfigWindow, snap: &Snapshot) {
    let cfg = &snap.config;
    // What the window wears - a hovered palette tile's colours while one is hovered.
    // It is one of the shell's own surfaces: it wears what they wear.
    let pal = &cfg.frame.skin.window_palette(&snap.palette);
    let theme = ui.global::<Theme>();
    theme.set_alarm(rgb(pal.alarm));
    theme.set_background(rgb(pal.background));
    theme.set_foreground(rgb(pal.foreground));
    theme.set_accent(rgb(pal.accent));
    theme.set_surface(rgb(pal.surface()));
    theme.set_surface_hover(rgb(pal.hover(pal.surface())));
    theme.set_surface_pressed(rgb(pal.pressed(pal.surface())));
    theme.set_accent_hover(rgb(pal.hover(pal.accent)));
    theme.set_accent_pressed(rgb(pal.pressed(pal.accent)));
    theme.set_stroke(rgb(pal.stroke()));
    theme.set_secondary(rgb(pal.secondary()));
    theme.set_disabled(rgb(pal.disabled()));
    // Empty only before `icon_font::resolve` ran (tests); the markup's default stands then.
    if !icon_font::family().is_empty() {
        theme.set_icon_font(icon_font::family().into());
    }

    // Presets. The tiles never change, so they are set once.
    if ui.get_palette_presets().row_count() == 0 {
        ui.set_palette_presets(presets(settings::palette_presets().iter().map(|p| PresetData {
            name: p.name.into(),
            swatches: ModelRc::new(VecModel::from(
                [p.palette.background, p.palette.foreground, p.palette.accent, p.palette.muted, p.palette.alarm]
                    .map(rgb)
                    .to_vec(),
            )),
            ..PresetData::default()
        })));
        ui.set_density_presets(presets(
            settings::density_presets().iter().map(|d| PresetData { name: d.name.into(), ..PresetData::default() }),
        ));
        ui.set_motion_presets(presets(settings::motion_presets().iter().enumerate().map(|(i, m)| PresetData {
            name: m.name.into(),
            path: ModelRc::new(VecModel::from(settings::motion_demo(i))),
            caption: settings::demo_caption(m.strip.speed, m.strip.bounce).into(),
            ..PresetData::default()
        })));
    }
    let current = |axis| snap.preset(axis).current.map_or(-1, |i| i as i32);
    ui.set_palette_current(current(PresetAxis::Palette));
    ui.set_density_current(current(PresetAxis::Density));
    ui.set_motion_current(current(PresetAxis::Motion));
    ui.set_palette_revert(snap.preset(PresetAxis::Palette).revert);
    ui.set_density_revert(snap.preset(PresetAxis::Density).revert);
    ui.set_motion_revert(snap.preset(PresetAxis::Motion).revert);

    // Mouse and keyboard.
    set_words(ui.get_mouse_mod_options(), &settings::MOD_NAMES, |m| ui.set_mouse_mod_options(m));
    ui.set_mouse_mod(choice_index("mouse.mod", cfg));
    // One named slider: its scale and its value, from one read of the table.
    macro_rules! set_slider {
        ($id:expr, $min:ident, $max:ident, $value:ident) => {{
            let (lo, hi, v) = slider($id, cfg);
            ui.$min(lo);
            ui.$max(hi);
            ui.$value(v);
        }};
    }
    set_slider!("mouse.px-per-unit", set_px_per_unit_minimum, set_px_per_unit_maximum, set_px_per_unit);
    ui.set_keytip_alphabet(shown("keyboard.keytip-alphabet", cfg).into());
    ui.set_chord_sheet(cfg.chord_sheet);

    // Layout.
    set_slider!(GAP, set_gap_minimum, set_gap_maximum, set_gap);
    set_slider!("layout.margin-left", set_margin_minimum, set_margin_maximum, set_margin_left);
    set_slider!("layout.margin-right", set_margin_minimum, set_margin_maximum, set_margin_right);
    set_slider!("layout.margin-top", set_margin_minimum, set_margin_maximum, set_margin_top);
    set_slider!("layout.margin-bottom", set_margin_minimum, set_margin_maximum, set_margin_bottom);
    set_slider!("layout.floating-width", set_floating_width_minimum, set_floating_width_maximum, set_floating_width);
    set_slider!("layout.floating-height", set_floating_height_minimum, set_floating_height_maximum, set_floating_height);

    // Windows.
    set_words(ui.get_width_options(), &settings::WIDTHS, |m| ui.set_width_options(m));
    // A fraction the file wrote (`0.4`) is none of the four: no segment lights.
    ui.set_default_width(choice_index("window.default-width", cfg));
    let words = cycle_words(cfg);
    let chips: Vec<ChipData> = settings::width_chips(&words)
        .into_iter()
        .map(|c| ChipData { word: c.word.into(), left: c.left, right: c.right, remove: c.remove })
        .collect();
    // Replaced only when it changed, so a chip keeps its focus across an unrelated edit.
    if ui.get_width_cycle().iter().ne(chips.iter().cloned()) {
        ui.set_width_cycle(ModelRc::new(VecModel::from(chips)));
    }
    ui.set_width_cycle_can_add(settings::can_add_width(&words));
    ui.set_full_width_when_alone(cfg.full_width_when_alone);
    ui.set_corners(choice_index("window.corners", cfg));

    // Named workspaces and columns. Replaced only when they changed, so a name field
    // being typed in keeps its draft across an unrelated edit.
    let workspaces: Vec<WorkspaceData> = settings::workspace_records(&cfg.workspaces, &snap.outputs)
        .into_iter()
        .map(|w| WorkspaceData {
            name: w.name.into(),
            slots: strings(w.slots),
            slot: w.slot.map_or(-1, |s| s as i32),
            outputs: strings(w.outputs),
            output: w.output as i32,
            unfamiliar: w.unfamiliar,
        })
        .collect();
    sync(ui.get_workspaces(), workspaces, |m| ui.set_workspaces(m));
    let columns: Vec<ColumnData> =
        cfg.columns.iter().map(|c| ColumnData { name: c.name.as_str().into(), tabbed: c.tabbed }).collect();
    sync(ui.get_columns(), columns, |m| ui.set_columns(m));
    // What a record press is read against (see `on_record` in [`wire`]).
    SHOWN.with(|s| *s.borrow_mut() = Some(snap.clone()));

    // Appearance. A role's swatches are kept when they did not change, so a focused swatch
    // keeps its focus across the snapshot its own press brings back.
    let colours = colour_rows(ui.get_colours(), settings::COLOURS, snap);
    sync(ui.get_colours(), colours, |m| ui.set_colours(m));
    let rings = colour_rows(ui.get_ring_colours(), settings::FOCUS, snap);
    sync(ui.get_ring_colours(), rings, |m| ui.set_ring_colours(m));
    sync(ui.get_contrast(), snap.contrast.iter().map(|l| SharedString::from(l.as_str())).collect(), |m| {
        ui.set_contrast(m)
    });
    sync(ui.get_appearance_knobs(), knobs(settings::COLOURS, cfg), |m| ui.set_appearance_knobs(m));
    sync(ui.get_ring_knobs(), knobs(settings::FOCUS, cfg), |m| ui.set_ring_knobs(m));
    sync(ui.get_opacity_knobs(), knobs(settings::OPACITY, cfg), |m| ui.set_opacity_knobs(m));
    sync(ui.get_chrome_knobs(), knobs(settings::CHROME, cfg), |m| ui.set_chrome_knobs(m));
    // The mini bar and the frame sketch draw the edges' thickness.
    ui.set_bar_height_px(cfg.top_height() as f32);
    let edges = cfg.shell_settings().edges;
    ui.set_frame_thickness_px(edges[Side::Right as usize].thickness.unwrap_or(crate::model::shell_config::RIM_DEFAULT) as f32);
    ui.set_frame_bar_width_px(edges[Side::Left as usize].thickness.unwrap_or(crate::model::shell_config::BAR_WIDTH_DEFAULT) as f32);
    sync(ui.get_strip_motion_knobs(), knobs(settings::MOTION_STRIP, cfg), |m| ui.set_strip_motion_knobs(m));
    sync(ui.get_workspace_motion_knobs(), knobs(settings::MOTION_WORKSPACES, cfg), |m| {
        ui.set_workspace_motion_knobs(m)
    });
    sync(ui.get_overview_motion_knobs(), knobs(settings::MOTION_OVERVIEW, cfg), |m| ui.set_overview_motion_knobs(m));
    sync(ui.get_motion_system_knobs(), knobs(settings::MOTION_SYSTEM, cfg), |m| ui.set_motion_system_knobs(m));

    // Program.
    ui.set_autostart(snap.autostart);
    ui.set_reduced_motion(snap.reduced_motion);
    // The bar (ADR 0008), and the shell.
    bar_tab(ui, snap);
    shell_tab(ui, snap);
    ui.set_icon_font(snap.icon_font.as_str().into());
    let (r, g, b) = (pal.background >> 16 & 0xFF, pal.background >> 8 & 0xFF, pal.background & 0xFF);
    ui.set_dark_page(r * 299 + g * 587 + b * 114 < 128_000);

    // Input: the masking key, and the one Mouse row that is not a named control.
    ui.set_mask_key(format!("0x{:02X}", cfg.mask_vk).into());
    ui.set_mask_armed(snap.mask_armed);
    let mut mouse = knobs(settings::MOUSE, cfg);
    mouse.retain(|k| k.key == "experimental.native-resize");
    sync(ui.get_mouse_knobs(), mouse, |m| ui.set_mouse_knobs(m));
    sync(ui.get_overview_knobs(), knobs(settings::OVERVIEW, cfg), |m| ui.set_overview_knobs(m));
    sync(ui.get_corner_knobs(), knobs(settings::HOT_CORNERS, cfg), |m| ui.set_corner_knobs(m));
    // The hot-corner effects leave the rows for their tiles.
    sync(ui.get_corner_effects(), knobs(settings::CORNER_EFFECTS, cfg), |m| ui.set_corner_effects(m));
    sync(ui.get_content_drag_knobs(), knobs(settings::CONTENT_DRAG, cfg), |m| ui.set_content_drag_knobs(m));
    // Shelf: the master switch leads, the button's choice follows, the plain rows come last.
    let mut shelf = knobs(settings::SHELF, cfg);
    let rest = shelf.split_off(1);
    sync(ui.get_shelf_switch_knobs(), shelf, |m| ui.set_shelf_switch_knobs(m));
    sync(ui.get_shelf_knobs(), rest, |m| ui.set_shelf_knobs(m));
    set_words(ui.get_shelf_button_options(), &config::SHELF_BUTTONS, |m| ui.set_shelf_button_options(m));
    ui.set_shelf_button(choice_index("shelf.button", cfg));
    ui.set_overview_left_drag(choice_index("layout.overview-left-drag", cfg));
    ui.set_overview_shift_wheel(choice_index("layout.overview-shift-wheel", cfg));
    ui.set_overview_load_hold(choice_index("layout.overview-load-hold", cfg));
    ui.set_center_focused_column(choice_index("layout.center-focused-column", cfg));
    ui.set_stay_on_empty_workspace(cfg.stay_on_empty_workspace);
    ui.set_open_on_pointer_monitor(cfg.open_on_pointer_monitor);

    preview_at(ui);
    ui.set_status(snap.status.as_str().into());
    ui.set_dirty(snap.dirty > 0);
    bindings(ui, snap);
    rules(ui, snap);
}

/// **The pick card** (`rules-redesign` R-05): the window's fields, the rule already catching it,
/// and - from what the window has ticked - the live "would catch" line. A window the card has not
/// shown yet starts with Program ticked by file name; the ticks are the window's own (Slint's),
/// so nothing goes to the model until Create.
fn card(ui: &ConfigWindow, snap: &Snapshot) {
    let Some(c) = snap.picked.as_ref() else {
        ui.set_has_card(false);
        ui.set_card_key("".into());
        return;
    };
    let key = format!("{:?}", c.id);
    if ui.get_card_key() != key.as_str() {
        ui.set_card_key(key.into());
        ui.set_card_program(true);
        ui.set_card_full_path(false);
        ui.set_card_class_on(false);
        ui.set_card_title_on(false);
        ui.set_card_title_text(c.id.title.clone().unwrap_or_default().into());
    }
    let text = |v: &Option<String>| SharedString::from(v.as_deref().unwrap_or(""));
    ui.set_has_card(true);
    ui.set_card_class(text(&c.id.class));
    ui.set_card_exe(text(&c.id.exe));
    ui.set_card_file(c.id.exe.as_deref().and_then(|e| e.rsplit(['\\', '/']).next()).unwrap_or("").into());
    ui.set_card_title(text(&c.id.title));
    ui.set_card_link(c.link.as_ref().map_or("", |(_, name)| name.as_str()).into());
    ui.set_card_link_at(c.link.as_ref().map_or(-1, |(at, _)| *at as i32));
    ui.set_card_stem(rule_editor::captured_name(&c.id).unwrap_or_default().into());
    let rows = card_rows(ui, snap);
    let caught = rule_editor::pick_catches(&rows, &snap.windows);
    let titles: Vec<&str> = caught.iter().take(5).map(|&w| snap.windows[w].title.as_deref().unwrap_or("(no title)")).collect();
    let line = match caught.len() {
        _ if rows.is_empty() => "Tick something to recognise this window by.".to_string(),
        0 => "Would catch no open window.".to_string(),
        1 => format!("Would catch 1 open window: {}", titles.join(", ")),
        n if n > titles.len() => format!("Would catch {n} open windows: {}, and {} more", titles.join(", "), n - titles.len()),
        n => format!("Would catch {n} open windows: {}", titles.join(", ")),
    };
    ui.set_card_count_line(line.into());
    ui.set_card_ready(!rows.is_empty());
}

/// What the card's ticks would write for the picked window.
fn card_rows(ui: &ConfigWindow, snap: &Snapshot) -> Vec<(Field, Op, bool, String)> {
    let Some(c) = snap.picked.as_ref() else { return Vec::new() };
    let choice = PickChoice {
        program: ui.get_card_program(),
        full_path: ui.get_card_full_path(),
        class: ui.get_card_class_on(),
        title: ui.get_card_title_on().then(|| ui.get_card_title_text().to_string()),
    };
    rule_editor::pick_conditions(&c.id, &choice)
}

/// **The Rules tab** (`configurator-port/10`): the rail from the snapshot's rules, and the
/// chosen one's panel - kept in range as rules come and go, the first when none is chosen.
/// Run on every snapshot and whenever the choice or the new condition row moves.
/// What a typed or chosen word is stored as: a monitor by its device name, a layer by its word.
fn stored_word(id: &str, word: &str) -> String {
    match word {
        w if id == rule_editor::RULE_MONITOR => {
            let outputs = SHOWN.with(|s| s.borrow().as_ref().map(|s| s.outputs.clone())).unwrap_or_default();
            settings::stored_monitor(w, &outputs)
        }
        w if id == rule_editor::RULE_ACTION => LAYERS.iter().find(|(label, _)| *label == w).map_or(w, |(_, word)| word).to_string(),
        w => w.to_string(),
    }
}

/// An edit of exception `exception` of rule `at`: the parent's `Ruled` around the exception's.
fn exception_edit(at: usize, exception: usize, inner: Value) -> Value {
    Value::Ruled { index: at, inner: Box::new(Value::Ruled { index: exception, inner: Box::new(inner) }) }
}

/// A needle typed in an any-of block: it replaces that entry, or (a row past the end) adds one
/// that reads like the last entry, which is the field and operator the owner was just using.
fn any_entry_edit(list: &[rules::Criterion], row: usize, needle: &str) -> Option<Value> {
    let like = list.get(row).or(list.last())?;
    let field = Field::ALL.iter().position(|f| *f == like.field())?;
    let operator = OPERATORS.iter().position(|(_, o, n)| *o == like.op() && *n == like.negated())?;
    rule_editor::list_edit(list, CondOp::Set { row, field, operator, needle: needle.into() })
}

fn rules(ui: &ConfigWindow, snap: &Snapshot) {
    if ui.get_condition_fields().row_count() == 0 {
        ui.set_condition_fields(strings(Field::ALL.iter().map(|f| f.word().to_string()).collect()));
        ui.set_condition_field_badges(ModelRc::new(VecModel::from(Field::ALL.iter().map(|f| field_badge(*f)).collect::<Vec<i32>>())));
        ui.set_condition_operators(strings(OPERATORS.iter().map(|(w, ..)| w.to_string()).collect()));
    }
    let rows: Vec<RailItem> = snap
        .rules
        .iter()
        .enumerate()
        .map(|(i, r)| RailItem {
            title: r.title.as_str().into(),
            detail: r.detail.as_str().into(),
            // The first open window the rule catches, else the program its condition names.
            icon: snap
                .config
                .rules
                .get(i)
                .and_then(|rule| rule_editor::catches(rule, &snap.windows).first().map(|&w| exe_icon(snap.windows[w].exe.as_deref())))
                .filter(|img| img.size().width > 0)
                .unwrap_or_else(|| exe_icon(r.exe.as_deref())),
            rank: i as i32 + 1,
            warn: !rule_editor::rule_conflicts(&snap.config, i, &snap.windows).is_empty(),
            branch: !r.exceptions.is_empty(),
            ..RailItem::default()
        })
        .collect();
    sync(ui.get_rule_rows(), rows, |m| ui.set_rule_rows(m));
    ui.set_picking(snap.picking);
    ui.set_pick_note(snap.pick_note.as_deref().unwrap_or("").into());
    card(ui, snap);

    let at = match snap.rules.len() {
        0 => -1,
        n => ui.get_rule_current().clamp(0, n as i32 - 1),
    };
    ui.set_rule_current(at);
    ui.set_rule_undo(snap.rule_undo.as_ref().map_or("", |(_, line)| line.as_str()).into());

    let Some((p, rule)) = usize::try_from(at).ok().and_then(|i| snap.rules.get(i).zip(snap.config.rules.get(i))) else {
        ui.set_rule_drafting(false);
        return;
    };
    let cfg = &snap.config;
    ui.set_rule_name(p.name.as_str().into());
    if ui.get_layer_options().row_count() == 0 {
        ui.set_layer_options(strings(LAYERS.iter().map(|(label, _)| label.to_string()).collect()));
    }
    let c = effect_choices(snap, &rule.properties);
    ui.set_rule_layer(c.layer);
    ui.set_rule_workspace(c.workspace);
    ui.set_rule_monitor(c.monitor);
    ui.set_rule_width(c.width);
    ui.set_rule_column(c.column);
    ui.set_rule_corners(c.corners);
    ui.set_rule_opacity(c.opacity);
    ui.set_rule_float(c.float);
    ui.set_rule_anchor(c.anchor);
    let effect = |key: &str, label: &str, note: &str| EffectData { key: key.into(), label: label.into(), note: note.into() };
    let entry = |e: RuleEffect| effect(e.key(), e.key(), e.note());
    let set = rule_editor::effects_set(&rule.properties);
    let mut effects: Vec<EffectData> = set.iter().copied().map(entry).collect();
    if rule_editor::shows_float(&rule.properties) {
        let at = set.first().map_or(0, |e| usize::from(*e == RuleEffect::Layer));
        effects.insert(at, effect("Float", "Float size & position", "Empty: its own size, centred"));
    }
    ui.set_rule_empty(rule.criteria.is_empty() && effects.is_empty());
    sync(ui.get_rule_effects(), effects, |m| ui.set_rule_effects(m));
    let addable = rule_editor::effects_available(cfg, &snap.outputs, rule).into_iter().map(entry).collect();
    sync(ui.get_rule_addable(), addable, |m| ui.set_rule_addable(m));
    let conflicts = rule_editor::conflict_lines(cfg, at as usize, &snap.windows)
        .into_iter()
        .map(|c| ConflictData {
            text: c.text.into(),
            by: c.by as i32,
            name: c.name.into(),
            effect: c.effect.into(),
        })
        .collect();
    sync(ui.get_rule_conflicts(), conflicts, |m| ui.set_rule_conflicts(m));
    let caught = rule_editor::catches_tagged(rule, &snap.windows);
    let (line, alarm) = match (rule.criteria.is_empty(), caught.len()) {
        (true, _) => (format!("No conditions — this rule catches every window ({} open now)", snap.windows.len()), true),
        (false, 0) => ("No open window matches right now.".to_string(), false),
        (false, 1) => ("Catches 1 open window now:".to_string(), false),
        (false, n) => (format!("Catches {n} open windows now:"), false),
    };
    ui.set_rule_catch_line(line.into());
    ui.set_rule_catch_alarm(alarm);
    let chips = if rule.criteria.is_empty() { Vec::new() } else { caught };
    let chips = chips
        .into_iter()
        .map(|(w, exception)| {
            let w = &snap.windows[w];
            let tag = exception.map_or(String::new(), |j| format!("exception {}", j + 1));
            RailItem { title: w.title.clone().unwrap_or_default().into(), tag: tag.into(), icon: exe_icon(w.exe.as_deref()), ..RailItem::default() }
        })
        .collect();
    sync(ui.get_rule_catch_chips(), chips, |m| ui.set_rule_catch_chips(m));
    let data = |rows: &[rule_editor::ConditionRow]| -> Vec<ConditionData> {
        rows.iter().map(|c| ConditionData { field: c.field as i32, operator: c.operator as i32, needle: c.needle.as_str().into() }).collect()
    };
    let mut conditions = data(&p.conditions);
    if ui.get_rule_drafting() {
        conditions.push(ui.get_rule_draft());
    }
    sync(ui.get_rule_conditions(), conditions, |m| ui.set_rule_conditions(m));
    sync(ui.get_rule_any_of(), data(&p.any_of), |m| ui.set_rule_any_of(m));
    let shown = ui.get_rule_exceptions();
    let exceptions = p
        .exceptions
        .iter()
        .zip(&rule.exceptions)
        .enumerate()
        .map(|(xi, (x, exception))| {
            let row = |e: &rule_editor::ExceptionEffect| ExceptionEffectData {
                key: e.effect.key().into(),
                label: e.effect.key().into(),
                note: e.effect.note().into(),
                inherited: e.inherited,
            };
            let mut effects: Vec<ExceptionEffectData> = x.effects.iter().map(row).collect();
            if rule_editor::shows_float(&x.shown) {
                let at = effects.first().map_or(0, |e| usize::from(e.key == RuleEffect::Layer.key()));
                let float = ExceptionEffectData { key: "Float".into(), label: "Float size & position".into(), note: "Empty: its own size, centred".into(), inherited: x.float_inherited };
                effects.insert(at, float);
            }
            // The "+ Condition" card with no needle yet, last, as the rule's own.
            let mut conditions = data(&x.conditions);
            if usize::try_from(ui.get_exception_drafting()).is_ok_and(|d| d == xi) {
                conditions.push(ui.get_exception_draft());
            }
            // Models compare by pointer: a fresh one would rebuild the card, and a focused field in it.
            let old = shown.row_data(xi).unwrap_or_default();
            ExceptionData {
                addable: kept(old.addable, rule_editor::exception_effects_available(cfg, &snap.outputs, rule, exception).into_iter().map(entry).collect()),
                conditions: kept(old.conditions, conditions),
                any_of: kept(old.any_of, data(&x.any_of)),
                effects: kept(old.effects, effects),
                choices: kept_choices(old.choices, effect_choices(snap, &x.shown)),
                note: x.note.as_str().into(),
                alone: x.alone.as_deref().unwrap_or("").into(),
                hint: x.hint.unwrap_or("").into(),
            }
        })
        .collect();
    sync(shown, exceptions, |m| ui.set_rule_exceptions(m));
}

/// **What an effect's controls show** for these properties - the rule's own, or an exception's with
/// the parent's under each inherited row: the one place the rule and every exception build them.
fn effect_choices(snap: &Snapshot, props: &rules::Properties) -> EffectChoices {
    let cfg = &snap.config;
    let v = rule_editor::effect_values(props);
    let (workspace, slots) = rule_editor::workspace_cell(cfg, &snap.outputs, Some(props));
    let mut monitor = choice_of(settings::contain_monitor(&snap.outputs, &v.monitor), &v.monitor);
    monitor.options = strings(monitor.options.iter().map(|w| settings::monitor_word(&w, &snap.outputs)).collect());
    let widths: Vec<String> = settings::WIDTHS.iter().map(|w| w.to_string()).collect();
    let columns: Vec<String> = cfg.columns.iter().map(|c| c.name.clone()).collect();
    let shapes: Vec<String> = settings::CORNERS.iter().map(|w| w.to_string()).collect();
    let anchors: Vec<String> = rules::Anchor::ALL.iter().map(|a| a.word().to_string()).collect();
    // Unset means top-left (spec): the box says so rather than showing nothing.
    let anchor = if v.anchor.is_empty() { rules::Anchor::default().word() } else { &v.anchor };
    EffectChoices {
        layer: LAYERS.iter().position(|(_, word)| *word == v.action.unwrap_or("")).unwrap_or(0) as i32,
        workspace: choice(&slots, &workspace),
        monitor,
        width: choice(&widths, &v.width),
        column: choice(&columns, &v.column),
        corners: choice(&shapes, props.corners.map_or("", |c| c.word())),
        float: strings(v.float.to_vec()),
        anchor: choice(&anchors, anchor),
        opacity: OpacityChoice {
            active: props.active_opacity.map_or(-1, i32::from),
            inactive: props.inactive_opacity.map_or(-1, i32::from),
            fallback_active: i32::from(cfg.active_opacity),
            fallback_inactive: i32::from(cfg.inactive_opacity),
            min: i32::from(config::OPACITY.0),
            max: i32::from(config::OPACITY.1),
        },
    }
}

/// `new` on the lists `old` already holds, so choices that did not change compare equal.
fn kept_choices(old: EffectChoices, new: EffectChoices) -> EffectChoices {
    let choice = |old: ChoiceData, new: ChoiceData| ChoiceData { options: kept(old.options, new.options.iter().collect()), ..new };
    EffectChoices {
        workspace: choice(old.workspace, new.workspace),
        monitor: choice(old.monitor, new.monitor),
        width: choice(old.width, new.width),
        column: choice(old.column, new.column),
        corners: choice(old.corners, new.corners),
        float: kept(old.float, new.float.iter().collect()),
        anchor: choice(old.anchor, new.anchor),
        ..new
    }
}

/// A condition field's badge kind (`FieldBadge` in `components.slint`): the one place a field maps
/// to its mark, for the rows, the field list and later any-of entries.
fn field_badge(f: Field) -> i32 {
    match f {
        Field::Exe => 0,
        Field::Class => 1,
        Field::Title => 2,
    }
}

/// A choice: the declared words, and the live value kept (and marked) when it is none of them;
/// `current` is -1 while nothing is chosen.
fn choice(declared: &[String], live: &str) -> ChoiceData {
    choice_of(settings::contain_choice(declared, live), live)
}

fn choice_of(kept: Vec<(String, bool)>, live: &str) -> ChoiceData {
    let current = kept.iter().position(|(w, _)| !live.trim().is_empty() && crate::model::config::same_key(w, live)).map_or(-1, |i| i as i32);
    let alarm = kept.last().is_some_and(|(_, unfamiliar)| *unfamiliar);
    let options = kept.into_iter().map(|(w, _)| w).collect();
    ChoiceData { options: strings(options), current, alarm }
}

thread_local! {
    /// A program's icon as Slint draws it, per executable - read once, and one `Image` so a
    /// rail row is equal to itself across snapshots.
    static ICONS: RefCell<Vec<(String, slint::Image)>> = const { RefCell::new(Vec::new()) };
}

/// **The rail's app icon**: the executable's own, through the bar's cache. Nothing (an
/// empty image) for a rule naming no executable, or one whose icon cannot be read.
fn exe_icon(exe: Option<&str>) -> slint::Image {
    let Some(exe) = exe else {
        return slint::Image::default();
    };
    let key = exe.to_lowercase();
    ICONS.with(|cache| {
        if let Some((_, image)) = cache.borrow().iter().find(|(k, _)| *k == key) {
            return image.clone();
        }
        let image = icons::icon_for(exe)
            .map(|(w, h, mut px)| {
                // BGRA, as the bar draws it, to Slint's RGBA.
                px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(&px, w as u32, h as u32))
            })
            .unwrap_or_default();
        cache.borrow_mut().push((key, image.clone()));
        image
    })
}

/// **The Bindings tab** (`configurator-port/09`): the rail from the model's lines, narrowed
/// by the window's filter; the chosen action (the first, until one is chosen) with its chord;
/// and the note - "press now" while Record waits on it, else the model's note about its
/// last chord. Run on every snapshot and whenever the filter or the choice moves.
fn bindings(ui: &ConfigWindow, snap: &Snapshot) {
    let lines = settings::binding_lines(&snap.config);
    let split = |l: &str| l.split_once(" = ").map_or((l.to_string(), String::new()), |(a, c)| (a.into(), c.into()));
    let mut action = ui.get_binding_action().to_string();
    if action.is_empty() {
        action = lines.first().map(|l| split(l).0).unwrap_or_default();
        ui.set_binding_action(action.as_str().into());
    }
    let rows: Vec<RailItem> = settings::filtered_bindings(&lines, &ui.get_binding_filter())
        .into_iter()
        .map(|i| {
            let (title, tag) = split(&lines[i]);
            RailItem { title: title.into(), tag: tag.into(), ..RailItem::default() }
        })
        .collect();
    let current = rows.iter().position(|r| r.title == action.as_str()).map_or(-1, |i| i as i32);
    sync(ui.get_binding_rows(), rows, |m| ui.set_binding_rows(m));
    ui.set_binding_current(current);
    let chord = lines.iter().map(|l| split(l)).find(|(a, _)| *a == action).map(|(_, c)| c).unwrap_or_default();
    ui.set_binding_chord(chord.into());
    let waiting = snap.recording.as_deref() == Some(action.as_str());
    ui.set_recording_any(snap.recording.is_some());
    ui.set_binding_recording(waiting);
    let (note, warn) = match &snap.chord_note {
        _ if waiting => ("Press the chord now. Esc cancels.".to_string(), false),
        Some(n) if n.action == action => (n.text.clone(), n.warn),
        _ => (String::new(), false),
    };
    ui.set_binding_note(note.into());
    ui.set_binding_warn(warn);
}

/// **Callbacks -> intents.** `send` is the queue in the running program and a plain
/// `Vec` in a test. The three ways out hide the window here, on its own thread; the pump
/// only hears that it happened.
///
/// Every control reports its settings-table id; an id the table does not know says
/// nothing, and so does a choice index past the table's list.
pub fn wire(ui: &ConfigWindow, send: impl Fn(Intent) + Clone + 'static) {
    wire_bar(ui, send.clone());
    let s = send.clone();
    ui.on_slid(move |key, v| {
        if let Some(id) = settings::table_id(&key) {
            s(Intent::Edit(id, Value::Text(settings::kind_of(id).unwrap_or(Kind::Number).spell_slid(v))));
        }
    });
    // A slider let go: the Motion demo plays that movement's speed and bounce.
    let weak = ui.as_weak();
    ui.on_released(move |key, v| {
        let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) else { return };
        if let Some((caption, path)) = settings::knob_demo(&snap.config, &key, f64::from(v)) {
            ui.invoke_play_demo(ModelRc::new(VecModel::from(path)), caption.into());
        }
    });
    let s = send.clone();
    ui.on_chosen(move |key, i| {
        let Some(id) = settings::table_id(&key) else { return };
        let (Some(kind), Ok(i)) = (settings::kind_of(id), usize::try_from(i)) else { return };
        if let Some(name) = kind.choices().get(i) {
            s(Intent::Edit(id, Value::Chosen(name)));
        }
    });
    let s = send.clone();
    ui.on_named(move |key, word| {
        let Some(id) = settings::table_id(&key) else { return };
        let Some(kind) = settings::kind_of(id) else { return };
        if let Some(name) = kind.choices().iter().find(|n| **n == word.as_str()) {
            s(Intent::Edit(id, Value::Chosen(name)));
        }
    });
    let s = send.clone();
    ui.on_typed(move |key, text| {
        if let Some(id) = settings::table_id(&key) {
            s(Intent::Edit(id, Value::Text(text.into())));
        }
    });
    let s = send.clone();
    ui.on_switched(move |key, on| {
        if let Some(id) = settings::table_id(&key) {
            s(Intent::Edit(id, Value::Flag(on)));
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_chip(move |key, press, i| {
        let (Some(id), Some(ui)) = (settings::table_id(&key), weak.upgrade()) else { return };
        let words: Vec<String> = ui.get_width_cycle().iter().map(|c| c.word.into()).collect();
        let i = usize::try_from(i).unwrap_or(usize::MAX);
        let op = match press {
            ChipPress::MoveLeft => ChipOp::MoveLeft(i),
            ChipPress::MoveRight => ChipOp::MoveRight(i),
            ChipPress::Remove => ChipOp::Remove(i),
            ChipPress::Add => ChipOp::Add,
        };
        if let Some(value) = settings::width_cycle_edit(&words, op) {
            s(Intent::Edit(id, value));
        }
    });
    let s = send.clone();
    ui.on_preset(move |axis, i| {
        if let (Some(axis), Ok(i)) = (axis_of(axis), usize::try_from(i)) {
            s(Intent::ApplyPreset(axis, i));
        }
    });
    let s = send.clone();
    ui.on_preview(move |axis, i| {
        if let Some(axis) = axis_of(axis) {
            s(Intent::PreviewPreset(usize::try_from(i).ok().map(|i| (axis, i))));
        }
    });
    let s = send.clone();
    ui.on_from_wallpaper(move || s(Intent::FromWallpaper));
    let s = send.clone();
    ui.on_revert(move |axis| {
        if let Some(axis) = axis_of(axis) {
            s(Intent::RevertPreset(axis));
        }
    });
    let s = send.clone();
    ui.on_record(move |key, press, row, choice, text| {
        let Some(id) = settings::table_id(&key) else { return };
        let Some(snap) = SHOWN.with(|s| s.borrow().clone()) else { return };
        let cfg = &snap.config;
        let row = usize::try_from(row).unwrap_or(usize::MAX);
        // A choice named by its word (a screen reader's set-value) is found in the row's list -
        // a monitor by its bare device name as well as by its marked word.
        let pick = |list: fn(&settings::WorkspaceRecord) -> &Vec<String>| {
            usize::try_from(choice).ok().or_else(|| {
                let rec = settings::workspace_records(&cfg.workspaces, &snap.outputs).into_iter().nth(row)?;
                list(&rec).iter().position(|w| *w == text.as_str() || settings::stored_monitor(w, &snap.outputs) == text.as_str())
            })
        };
        let op = match press {
            RecordPress::Add => Some(RecordOp::Add),
            RecordPress::Remove => Some(RecordOp::Remove(row)),
            RecordPress::Rename => Some(RecordOp::Rename(row, text.to_string())),
            RecordPress::Slot => pick(|r| &r.slots).map(|k| RecordOp::Slot(row, k)),
            RecordPress::Output => pick(|r| &r.outputs).map(|k| RecordOp::Output(row, k)),
            RecordPress::Tabbed => Some(RecordOp::Tabbed(row, choice != 0)),
        };
        let value = op.and_then(|op| match id {
            "workspace" => settings::workspace_edit(&cfg.workspaces, &snap.outputs, op),
            "column" => settings::column_edit(&cfg.columns, op),
            _ => None,
        });
        if let Some(value) = value {
            s(Intent::Edit(id, value));
        }
    });
    let s = send.clone();
    ui.on_picked(move |key, hex| {
        if let Some(id) = settings::table_id(&key) {
            s(Intent::Edit(id, Value::Text(hex.into())));
        }
    });
    let s = send.clone();
    ui.on_more_colours(move |key| {
        if let Some(id) = settings::table_id(&key) {
            s(Intent::PickColour(id));
        }
    });
    let s = send.clone();
    ui.on_set_autostart(move |on| s(Intent::SetAutostart(on)));
    let s = send.clone();
    ui.on_open_log(move || s(Intent::OpenLog));
    ui.on_donate(|| {
        crate::shell::sources::open(crate::shell::tray::SUPPORT_URL);
    });
    let s = send.clone();
    ui.on_dump_refusals(move || s(Intent::DumpRefusals));
    let s = send.clone();
    ui.on_capture_mask(move || s(Intent::StartMaskCapture));
    let s = send.clone();
    ui.on_record_chord(move |action| s(Intent::StartChordRecord(action.into())));
    let s = send.clone();
    ui.on_bind_chord(move |action, chord| {
        s(Intent::Edit(settings::BINDINGS_CHORD, Value::Bound { action: action.into(), chord: chord.into() }))
    });
    // The filter and the choice are the window's view: redrawn here, nothing said.
    let weak = ui.as_weak();
    ui.on_bindings_view(move || {
        if let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) {
            bindings(&ui, &snap);
        }
    });
    // The Rules tab. The choice and the new condition row are the window's view.
    let weak = ui.as_weak();
    ui.on_rules_view(move || {
        if let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) {
            rules(&ui, &snap);
        }
    });
    // Add selects the rule it adds, Undo the rule it puts back - once the snapshot has it.
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_add_rule(move || {
        if let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) {
            ui.set_rule_current(snap.rules.len() as i32);
        }
        s(Intent::AddRule);
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_undo_rule_delete(move || {
        let back = SHOWN.with(|s| s.borrow().as_ref().and_then(|snap| snap.rule_undo.as_ref().map(|(at, _)| *at)));
        if let (Some(ui), Some(at)) = (weak.upgrade(), back) {
            ui.set_rule_current(at as i32);
        }
        s(Intent::UndoRuleDelete);
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_delete_rule(move |i| {
        let Ok(at) = usize::try_from(i) else { return };
        if let Some(ui) = weak.upgrade() {
            ui.set_rule_drafting(false);
        }
        s(Intent::DeleteRule(at));
    });
    // A rule moved keeps the choice: the moved rule is the chosen one, wherever it lands.
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_move_rule(move |from, to| {
        let (Ok(index), Ok(to_at)) = (usize::try_from(from), usize::try_from(to)) else { return };
        // The cached snapshot takes the same move, so an edit before the next snapshot arrives is
        // built from the moved rule, not from the neighbour that used to sit at its index.
        let moved = SHOWN.with(|shown| {
            let mut shown = shown.borrow_mut();
            let snap = shown.as_mut().filter(|snap| index.max(to_at) < snap.rules.len() && snap.rules.len() == snap.config.rules.len())?;
            let panel = snap.rules.remove(index);
            snap.rules.insert(to_at, panel);
            let rule = snap.config.rules.remove(index);
            snap.config.rules.insert(to_at, rule);
            Some(snap.clone())
        });
        if let Some(ui) = weak.upgrade() {
            ui.set_rule_current(to);
            if let Some(snap) = moved {
                rules(&ui, &snap);
            }
        }
        s(Intent::Edit(rule_editor::RULE_MOVE, Value::Ruled { index, inner: Box::new(Value::Selected(to_at)) }));
    });
    let s = send.clone();
    ui.on_copy_rules(move || s(Intent::CopyRulesToml));
    // Pick Window: the crosshair is the shell's; the window only asks for it.
    let s = send.clone();
    ui.on_start_pick(move || s(Intent::StartPick));
    // The mouse's door: press, drag, release (the retired window's gesture).
    let s = send.clone();
    ui.on_hold_pick(move || s(Intent::HoldPick));
    // ...and from inside a rule: the chosen rule takes what the release finds.
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_start_pick_here(move || {
        if let Some(at) = weak.upgrade().and_then(|ui| usize::try_from(ui.get_rule_current()).ok()) {
            s(Intent::StartPickInto(at));
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_hold_pick_here(move || {
        if let Some(at) = weak.upgrade().and_then(|ui| usize::try_from(ui.get_rule_current()).ok()) {
            s(Intent::HoldPickInto(at));
        }
    });
    let s = send.clone();
    ui.on_drop_pick(move || s(Intent::DropPick));
    let s = send.clone();
    ui.on_cancel_pick(move || s(Intent::CancelPick));
    let s = send.clone();
    ui.on_close_card(move || s(Intent::CloseReport));
    // Create chooses the rule it appends, as Add does.
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_create_from_card(move || {
        let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) else { return };
        let rows = card_rows(&ui, &snap);
        if rows.is_empty() {
            return;
        }
        ui.set_rule_current(snap.rules.len() as i32);
        ui.set_rule_drafting(false);
        s(Intent::CreateFromPick(rows));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_rule_edit(move |key, word| {
        let (Some(id), Some(ui)) = (rule_editor::rule_id(&key), weak.upgrade()) else { return };
        let Ok(index) = usize::try_from(ui.get_rule_current()) else { return };
        s(Intent::Edit(id, Value::Ruled { index, inner: Box::new(Value::Text(stored_word(id, &word))) }));
    });
    // An effect added takes its default, one stopped clears itself; both are ordinary edits.
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_add_effect(move |key| {
        let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) else { return };
        let (Ok(index), Some(effect)) = (usize::try_from(ui.get_rule_current()), RuleEffect::from_key(&key)) else { return };
        let Some(rule) = snap.config.rules.get(index) else { return };
        if let Some(value) = rule_editor::effect_default(&snap.config, &snap.outputs, rule, effect) {
            s(Intent::Edit(effect.id(), Value::Ruled { index, inner: Box::new(value) }));
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_stop_effect(move |key| {
        let (Some(ui), Some(effect)) = (weak.upgrade(), RuleEffect::from_key(&key)) else { return };
        let Ok(index) = usize::try_from(ui.get_rule_current()) else { return };
        s(Intent::Edit(effect.id(), Value::Ruled { index, inner: Box::new(effect.clearing()) }));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_condition(move |row, field, operator, needle| {
        let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) else { return };
        let (Ok(index), Ok(row)) = (usize::try_from(ui.get_rule_current()), usize::try_from(row)) else { return };
        let Some(rule) = snap.config.rules.get(index) else { return };
        let (Some(field), Some(operator)) = (
            Field::ALL.iter().position(|f| f.word() == field.as_str()),
            OPERATORS.iter().position(|(w, ..)| *w == operator.as_str()),
        ) else {
            return;
        };
        // The new row says nothing until it has a needle: it is only redrawn.
        if row == rule.criteria.len() {
            if needle.trim().is_empty() {
                ui.set_rule_draft(ConditionData { field: field as i32, operator: operator as i32, needle });
                return rules(&ui, &snap);
            }
            ui.set_rule_drafting(false);
        }
        if let Some(value) = rule_editor::conditions_edit(rule, CondOp::Set { row, field, operator, needle: needle.into() }) {
            s(Intent::Edit(rule_editor::RULE_CONDITIONS, Value::Ruled { index, inner: Box::new(value) }));
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_condition_removed(move |row| {
        let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) else { return };
        let (Ok(index), Ok(row)) = (usize::try_from(ui.get_rule_current()), usize::try_from(row)) else { return };
        let Some(rule) = snap.config.rules.get(index) else { return };
        if row == rule.criteria.len() {
            ui.set_rule_drafting(false);
            return rules(&ui, &snap);
        }
        if let Some(value) = rule_editor::conditions_edit(rule, CondOp::Remove(row)) {
            s(Intent::Edit(rule_editor::RULE_CONDITIONS, Value::Ruled { index, inner: Box::new(value) }));
        }
    });
    // "Or" and the block's entries, on the rule and (one `Ruled` deeper) on an exception.
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_or_pressed(move || {
        let Some(index) = weak.upgrade().and_then(|ui| usize::try_from(ui.get_rule_current()).ok()) else { return };
        s(Intent::Edit(rule_editor::RULE_OR, Value::Ruled { index, inner: Box::new(Value::Pressed) }));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_any_condition(move |row, needle| {
        let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) else { return };
        let (Ok(index), Ok(row)) = (usize::try_from(ui.get_rule_current()), usize::try_from(row)) else { return };
        let Some(rule) = snap.config.rules.get(index) else { return };
        if let Some(value) = any_entry_edit(&rule.any_of, row, &needle) {
            s(Intent::Edit(rule_editor::RULE_ANY_OF, Value::Ruled { index, inner: Box::new(value) }));
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_any_removed(move |row| {
        let (Some(ui), Ok(row)) = (weak.upgrade(), usize::try_from(row)) else { return };
        let Ok(index) = usize::try_from(ui.get_rule_current()) else { return };
        s(Intent::Edit(rule_editor::RULE_ANY_OF_REMOVE, Value::Ruled { index, inner: Box::new(Value::Selected(row)) }));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_exception_or(move |i| {
        let (Some(ui), Ok(exception)) = (weak.upgrade(), usize::try_from(i)) else { return };
        let Ok(at) = usize::try_from(ui.get_rule_current()) else { return };
        s(Intent::Edit(rule_editor::RULE_OR, exception_edit(at, exception, Value::Pressed)));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_exception_any_condition(move |i, row, needle| {
        let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) else { return };
        let (Ok(at), Ok(exception), Ok(row)) = (usize::try_from(ui.get_rule_current()), usize::try_from(i), usize::try_from(row)) else { return };
        let Some(rule) = snap.config.rules.get(at).and_then(|r| r.exceptions.get(exception)) else { return };
        if let Some(value) = any_entry_edit(&rule.any_of, row, &needle) {
            s(Intent::Edit(rule_editor::RULE_ANY_OF, exception_edit(at, exception, value)));
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_exception_any_removed(move |i, row| {
        let (Some(ui), Ok(exception), Ok(row)) = (weak.upgrade(), usize::try_from(i), usize::try_from(row)) else { return };
        let Ok(at) = usize::try_from(ui.get_rule_current()) else { return };
        s(Intent::Edit(rule_editor::RULE_ANY_OF_REMOVE, exception_edit(at, exception, Value::Selected(row))));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_add_exception(move || {
        let Some(index) = weak.upgrade().and_then(|ui| usize::try_from(ui.get_rule_current()).ok()) else { return };
        s(Intent::Edit(rule_editor::RULE_NEW, Value::Ruled { index, inner: Box::new(Value::Pressed) }));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_delete_exception(move |i| {
        let (Some(ui), Ok(exception)) = (weak.upgrade(), usize::try_from(i)) else { return };
        let Ok(at) = usize::try_from(ui.get_rule_current()) else { return };
        ui.set_exception_drafting(-1);
        s(Intent::DeleteException(at, exception));
    });
    // Inside an exception: the same edits as the rule's, one `Ruled` deeper.
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_start_pick_exception(move |i| {
        let (Some(ui), Ok(exception)) = (weak.upgrade(), usize::try_from(i)) else { return };
        let Ok(at) = usize::try_from(ui.get_rule_current()) else { return };
        s(Intent::StartPickIntoException(at, exception));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_hold_pick_exception(move |i| {
        let (Some(ui), Ok(exception)) = (weak.upgrade(), usize::try_from(i)) else { return };
        let Ok(at) = usize::try_from(ui.get_rule_current()) else { return };
        s(Intent::HoldPickIntoException(at, exception));
    });
    // The rule's own controls say which `rule.*` field and what word; here it lands one `Ruled` deeper.
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_exception_edit(move |i, key, word| {
        let (Some(ui), Ok(exception), Some(id)) = (weak.upgrade(), usize::try_from(i), rule_editor::rule_id(&key)) else { return };
        let Ok(at) = usize::try_from(ui.get_rule_current()) else { return };
        let value = Value::Text(stored_word(id, &word));
        s(Intent::Edit(id, exception_edit(at, exception, value)));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_exception_add_effect(move |i, key| {
        let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) else { return };
        let (Ok(at), Ok(exception), Some(effect)) = (usize::try_from(ui.get_rule_current()), usize::try_from(i), RuleEffect::from_key(&key)) else { return };
        let Some(rule) = snap.config.rules.get(at).and_then(|r| r.exceptions.get(exception)) else { return };
        if let Some(value) = rule_editor::effect_default(&snap.config, &snap.outputs, rule, effect) {
            s(Intent::Edit(effect.id(), exception_edit(at, exception, value)));
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_exception_stop(move |i, key| {
        let (Some(ui), Ok(exception), Some(effect)) = (weak.upgrade(), usize::try_from(i), RuleEffect::from_key(&key)) else { return };
        let Ok(at) = usize::try_from(ui.get_rule_current()) else { return };
        s(Intent::Edit(effect.id(), exception_edit(at, exception, effect.clearing())));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_exception_condition(move |i, row, field, operator, needle| {
        let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) else { return };
        let (Ok(at), Ok(exception), Ok(row)) = (usize::try_from(ui.get_rule_current()), usize::try_from(i), usize::try_from(row)) else { return };
        let Some(rule) = snap.config.rules.get(at).and_then(|r| r.exceptions.get(exception)) else { return };
        let (Some(field), Some(operator)) = (
            Field::ALL.iter().position(|f| f.word() == field.as_str()),
            OPERATORS.iter().position(|(w, ..)| *w == operator.as_str()),
        ) else {
            return;
        };
        // As the rule's: the new card says nothing until it has a needle, and is only redrawn.
        if row == rule.criteria.len() {
            if needle.trim().is_empty() {
                ui.set_exception_draft(ConditionData { field: field as i32, operator: operator as i32, needle });
                return rules(&ui, &snap);
            }
            ui.set_exception_drafting(-1);
        }
        if let Some(value) = rule_editor::conditions_edit(rule, CondOp::Set { row, field, operator, needle: needle.into() }) {
            s(Intent::Edit(rule_editor::RULE_CONDITIONS, exception_edit(at, exception, value)));
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_exception_condition_removed(move |i, row| {
        let (Some(ui), Some(snap)) = (weak.upgrade(), SHOWN.with(|s| s.borrow().clone())) else { return };
        let (Ok(at), Ok(exception), Ok(row)) = (usize::try_from(ui.get_rule_current()), usize::try_from(i), usize::try_from(row)) else { return };
        let Some(rule) = snap.config.rules.get(at).and_then(|r| r.exceptions.get(exception)) else { return };
        if row == rule.criteria.len() {
            ui.set_exception_drafting(-1);
            return rules(&ui, &snap);
        }
        if let Some(value) = rule_editor::conditions_edit(rule, CondOp::Remove(row)) {
            s(Intent::Edit(rule_editor::RULE_CONDITIONS, exception_edit(at, exception, value)));
        }
    });
    let s = send.clone();
    ui.on_apply(move || s(Intent::Apply));
    let leave = |intent: Intent| {
        let (s, weak) = (send.clone(), ui.as_weak());
        move || {
            s(intent.clone());
            if let Some(ui) = weak.upgrade() {
                hide(&ui);
            }
        }
    };
    ui.on_save_and_close(leave(Intent::SaveAndClose));
    ui.on_cancel(leave(Intent::Cancel));
    ui.on_dismiss(leave(Intent::Closed));
    // The caption's close: Slint hides the window itself.
    ui.window().on_close_requested(move || {
        keyboard::set_ours_foreground(false);
        send(Intent::Closed);
        retire();
        CloseRequestResponse::HideWindow
    });
}

// ------------------------------------------------------------------ the Top bar section (ADR 0008)

/// The wallpaper accent the configurator's previews stand in with.
const PREVIEW_WALLPAPER: u32 = 0xB4_A6_F0;

thread_local! {
    /// The config and monitors the Top bar section last showed: a pick, a drag or a field edit is the
    /// whole widget list with one thing changed, computed against exactly this.
    static BAR_SHOWN: RefCell<Option<(Config, Vec<config::Output>)>> = const { RefCell::new(None) };
    /// The logical sizes of the monitors in `BAR_SHOWN`, and the preview's displayed width in logical px.
    static BAR_SIZES: RefCell<Vec<(u32, u32)>> = const { RefCell::new(Vec::new()) };
    static MOCK_SHOWN_W: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
    /// The picture's pixel size now: what the pointer's fractions are taken of.
    static MOCK_PICTURE: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((960, 540)) };
}

fn bar_tab(ui: &ConfigWindow, snap: &Snapshot) {
    use crate::model::bar_style::{self as bs, TokenKind, PRESETS};
    use crate::model::bar_widgets as bw;
    let cfg = &snap.config;
    BAR_SHOWN.with(|b| *b.borrow_mut() = Some((cfg.clone(), snap.outputs.clone())));
    BAR_SIZES.with(|b| *b.borrow_mut() = snap.output_sizes.clone());
    ui.set_file_error(snap.file_error.clone().unwrap_or_default().into());
    if ui.get_bar_presets().row_count() == 0 {
        let pal = config::Palette::default();
        let tiles: Vec<BarPresetData> = PRESETS
            .iter()
            .map(|p| {
                let s = bs::preset(*p, bs::Theme::Dark);
                let c = s.colours(&pal, Some(PREVIEW_WALLPAPER));
                BarPresetData {
                    title: p.title().into(),
                    background: rgb(c.background),
                    foreground: rgb(c.foreground),
                    accent: rgb(c.accent),
                    surface: rgb(c.surface),
                    radius: (s.radius as f32 / 2.0).min(9.0),
                    pill_radius: (s.pill_radius as f32 / 2.0).min(5.0),
                    fill: s.active == bs::ActiveMark::Fill,
                    floating: s.shape != bs::Shape::Plank,
                }
            })
            .collect();
        ui.set_bar_presets(ModelRc::new(VecModel::from(tiles)));
        ui.set_widget_kind_options(ModelRc::new(VecModel::from(
            bw::KINDS.iter().map(|k| SharedString::from(k.title())).collect::<Vec<_>>(),
        )));
        ui.set_widget_kind_words(ModelRc::new(VecModel::from(
            bw::KIND_WORDS.iter().map(|w| SharedString::from(*w)).collect::<Vec<_>>(),
        )));
        ui.set_widget_action_options(ModelRc::new(VecModel::from(
            bw::action_choices()
                .into_iter()
                .map(|a| SharedString::from(if a.is_empty() { "(its own)".to_string() } else { a }))
                .collect::<Vec<_>>(),
        )));
    }
    ui.set_bar_preset(cfg.bar_preset as i32);
    let c = cfg.bar_style.colours(&cfg.palette, Some(PREVIEW_WALLPAPER));
    ui.set_bar_now(BarPresetData {
        background: rgb(c.background),
        foreground: rgb(c.foreground),
        accent: rgb(c.accent),
        surface: rgb(c.surface),
        fill: cfg.bar_style.active == bs::ActiveMark::Fill,
        ..BarPresetData::default()
    });
    let old = ui.get_bar_tokens();
    // The colour tokens are swatch rows of their own; the rest are the style card's rows.
    let old_colours = ui.get_bar_colours();
    let colours: Vec<ColourData> = bs::TOKENS
        .iter()
        .filter(|t| matches!(t.kind, TokenKind::Tint))
        .enumerate()
        .map(|(i, t)| {
            let key = format!("bar.{}", t.name);
            let fresh: Vec<SwatchData> = settings::role_swatches(&key).into_iter().map(swatch).collect();
            let swatches = match old_colours.row_data(i) {
                Some(o) if o.swatches.iter().eq(fresh.iter().cloned()) => o.swatches,
                _ => ModelRc::new(VecModel::from(fresh)),
            };
            ColourData {
                current: shown(&key, cfg).into(),
                key: key.into(),
                // "Bar ..." so no colour here shares its words with a window colour.
                label: format!("Bar {}", t.label.to_lowercase()).into(),
                note: t.note.into(),
                swatches,
                ..ColourData::default()
            }
        })
        .collect();
    sync(old_colours, colours, |m| ui.set_bar_colours(m));
    let tokens: Vec<TokenData> = bs::TOKENS
        .iter()
        .filter(|t| !matches!(t.kind, TokenKind::Tint))
        .enumerate()
        .map(|(n, t)| token_data(format!("bar.{}", t.name), t, &(t.get)(&cfg.bar_style), old.row_data(n)))
        .collect();
    sync(old, tokens, |m| ui.set_bar_tokens(m));
    let names: Vec<SharedString> = std::iter::once("All monitors".to_string())
        .chain(snap.outputs.iter().map(|o| o.label.clone().unwrap_or_else(|| o.name.clone())))
        .map(SharedString::from)
        .collect();
    ui.set_bar_monitor_options(ModelRc::new(VecModel::from(names)));
    bar_widgets_view(ui);
}

/// The logical size the mock stands for when the monitor's is not known.
const MOCK_MONITOR: (u32, u32) = (1920, 1080);

/// What draws the mock: given the window and a request, it makes the picture and sets it with
/// [`set_mock_image`], now or later. The program's is the render thread's ([`install_mock_painter`]);
/// a window with none keeps the picture it has.
pub type MockPainter = Box<dyn Fn(&ConfigWindow, crate::shell::mock::Request)>;

thread_local! {
    static PAINTER: RefCell<Option<MockPainter>> = const { RefCell::new(None) };
    /// What the picture shown was drawn from, so an unrelated edit does not draw it again.
    static MOCK_DRAWN: RefCell<[Option<(crate::model::shell_config::ShellSettings, crate::model::bar_style::BarStyle, config::Palette, Option<(i32, i32)>, Option<crate::shell::mock::ShowOpen>, (u32, u32))>; 3]> = const { RefCell::new([None, None, None]) };
    /// The pointer on the mock (picture pixels): what the preview outlines. It never opens anything.
    static MOCK_HOVER: RefCell<Option<(i32, i32)>> = const { RefCell::new(None) };
    /// The widgets' boxes as the painter laid them out, and the picture width (px) they are in.
    static MOCK_HITS: RefCell<(Vec<crate::shell::mock::MockHit>, u32)> = const { RefCell::new((Vec::new(), 1)) };
}

/// The painter's widget boxes as targets: the slot code the mock's pointer uses (`edge * 100 + place`),
/// the widget's flat index, and its box in the mock's logical px.
fn hit_targets(ui: &ConfigWindow) -> Vec<(i32, i32, crate::model::frame::Box2)> {
    use crate::model::frame::Box2;
    let (hits, pw) = MOCK_HITS.with(|h| h.borrow().clone());
    let k = MOCK_SHOWN_W.with(|w| w.get()) / pw.max(1) as f32;
    let edges = ui.get_edges();
    hits.iter()
        .filter_map(|h| {
            let e = edges.row_data(h.side as usize)?;
            let row = e.widgets.row_data(h.index)?;
            let place = (0..e.slots.row_count()).position(|p| e.slots.row_data(p).is_some_and(|s| s.index == row.index))?;
            Some((h.side as i32 * 100 + place as i32, row.index, Box2::new(h.at.l * k, h.at.t * k, h.at.r * k, h.at.b * k)))
        })
        .collect()
}

/// The widget's drawn box under a point of the mock (logical px), targets inflated to 12 px.
fn hit_at(ui: &ConfigWindow, x: f32, y: f32) -> Option<(i32, crate::model::frame::Box2)> {
    let t = hit_targets(ui);
    let boxes: Vec<(usize, _)> = t.iter().enumerate().map(|(n, t)| (n, t.2)).collect();
    crate::model::shell_pointer::top_hit(&boxes, crate::model::shell_pointer::MIN_HIT, x, y).map(|n| (t[n].0, t[n].2))
}

/// The painter's widget boxes of the picture just drawn: the widgets' hit areas and chips.
pub fn set_mock_hits(ui: &ConfigWindow, hits: Vec<crate::shell::mock::MockHit>, picture_w: u32) {
    MOCK_HITS.with(|h| *h.borrow_mut() = (hits, picture_w));
    mock_chips(ui);
}

/// Each widget's drawn box, by flat index, for the chips over the picture.
fn mock_chips(ui: &ConfigWindow) {
    let t = hit_targets(ui);
    let n = t.iter().map(|t| t.1 as usize + 1).max().unwrap_or(0);
    let mut chips = vec![ChipRect::default(); n];
    for (_, i, b) in t {
        chips[i as usize] = ChipRect { has: true, x: b.l, y: b.t, w: b.w(), h: b.h() };
    }
    ui.set_mock_chips(ModelRc::new(VecModel::from(chips)));
}

/// The pointer on the mock, as fractions of its picture (negative: away). A new spot of the picture
/// redraws it with the widget under it outlined.
fn mock_hover(ui: &ConfigWindow, x: f32, y: f32) {
    // shortcut: a 4 px grid of the picture, so moving along the mock redraws once per 4 px; upgrade to the widget's own box when two widgets sit closer than 4 px.
    let (pw, ph) = MOCK_PICTURE.with(|p| p.get());
    // Over a widget's hit area, the outline is the widget's own: the pointer stands at its centre.
    let shown = MOCK_SHOWN_W.with(|w| w.get());
    let centre = hit_at(ui, x * shown, y * shown).map(|(_, b)| ((b.l + b.r) / 2.0 / shown * pw as f32, (b.t + b.b) / 2.0 / shown * pw as f32));
    let at = (x >= 0.0 && y >= 0.0).then(|| match centre {
        Some((cx, cy)) => (cx as i32, cy as i32),
        None => ((x * pw as f32) as i32 / 4 * 4, (y * ph as f32) as i32 / 4 * 4),
    });
    if MOCK_HOVER.with(|h| std::mem::replace(&mut *h.borrow_mut(), at)) != at {
        bar_widgets_view(ui);
    }
}

pub fn set_mock_painter(painter: MockPainter) {
    PAINTER.with(|p| *p.borrow_mut() = Some(painter));
    MOCK_DRAWN.with(|d| *d.borrow_mut() = [None, None, None]);
}

/// The program's painter: the wallpaper once, the picture on the render thread, back to the window
/// through the event loop.
fn install_mock_painter() {
    // The wallpaper at the picture's size; a new size decodes it again.
    let wallpaper = RefCell::new(None::<((u32, u32), Option<(u32, u32, Vec<u8>)>)>);
    set_mock_painter(Box::new(move |_, mut request| {
        if request.target == Target::Shell {
            let size = (request.w, request.h);
            let mut cached = wallpaper.borrow_mut();
            if cached.as_ref().map(|c| c.0) != Some(size) {
                *cached = Some((size, wallpaper_bgra(|_, _| size)));
            }
            request.wallpaper = cached.as_ref().and_then(|c| c.1.clone());
        }
        let (w, h, target) = (request.w, request.h, request.target);
        crate::shell::curtain::mock(request, move |picture| {
            if let Ok((bgra, hits)) = picture {
                let _ = slint::invoke_from_event_loop(move || {
                    UI.with(|ui| {
                        if let Some(ui) = ui.borrow().as_ref() {
                            set_preview_image(ui, target, w, h, &bgra);
                            if target == Target::Shell {
                                set_mock_hits(ui, hits, w);
                            }
                        }
                    })
                });
            }
        });
    }));
}

/// Show premultiplied BGRA rows as the mock's picture.
pub fn set_mock_image(ui: &ConfigWindow, w: u32, h: u32, bgra: &[u8]) {
    set_preview_image(ui, Target::Shell, w, h, bgra);
}

/// Show premultiplied BGRA rows as the picture `target` asked for.
pub fn set_preview_image(ui: &ConfigWindow, target: Target, w: u32, h: u32, bgra: &[u8]) {
    let mut rgba = bgra.to_vec();
    rgba.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    let image = slint::Image::from_rgba8_premultiplied(slint::SharedPixelBuffer::clone_from_slice(&rgba, w, h));
    match target {
        Target::Shell => ui.set_shell_mock(image),
        Target::Widget => ui.set_widget_picture(image),
        Target::Strip => ui.set_style_strip(image),
    }
}

/// Ask the painter for the mock of the draft, when what it draws has changed. `here` keeps the
/// widgets of the monitor the page shows.
fn mock_request(ui: &ConfigWindow, cfg: &Config, here: &dyn Fn(&crate::model::bar_widgets::Widget) -> bool) {
    let mut shell = cfg.worn();
    shell.edges.iter_mut().for_each(|e| e.widgets.retain(|w| here(w)));
    // The monitor the page shows (the primary one for "All"), drawn at the displayed width times the window's scale.
    let sizes = BAR_SIZES.with(|b| b.borrow().clone());
    let outputs = BAR_SHOWN.with(|b| b.borrow().as_ref().map(|(_, o)| o.clone())).unwrap_or_default();
    let chosen = usize::try_from(ui.get_bar_monitor()).ok().and_then(|i| i.checked_sub(1));
    let at = chosen.or_else(|| outputs.iter().position(|o| o.primary)).unwrap_or(0);
    let (mw, mh) = sizes.get(at).copied().filter(|s| s.0 > 0 && s.1 > 0).unwrap_or(MOCK_MONITOR);
    ui.set_shell_monitor_w(mw as i32);
    ui.set_shell_monitor_h(mh as i32);
    let shown = MOCK_SHOWN_W.with(|w| w.get());
    let pw = if shown > 0.0 { (shown * ui.window().scale_factor()).round().max(1.0) as u32 } else { 960 };
    let ph = ((pw as f64 * mh as f64 / mw as f64).round() as u32).max(1);
    MOCK_PICTURE.with(|p| p.set((pw, ph)));
    draw(ui, Target::Shell, cfg, shell, (pw, ph), mw);
}

/// What the page has selected, to draw open: a widget's panel, else a drawer.
fn selected_open(ui: &ConfigWindow) -> Option<crate::shell::mock::ShowOpen> {
    use crate::shell::mock::ShowOpen;
    usize::try_from(ui.get_widget_selected()).ok().map(ShowOpen::Widget).or_else(|| usize::try_from(ui.get_drawer_selected()).ok().map(ShowOpen::Drawer))
}

/// Ask the painter for `target`'s picture of `shell`, when what it draws has changed.
fn draw(ui: &ConfigWindow, target: Target, cfg: &Config, shell: crate::model::shell_config::ShellSettings, (w, h): (u32, u32), monitor_w: u32) {
    // Only the monitor mock follows the pointer and shows the selection open.
    let (hover, show_open) = if target == Target::Shell { (MOCK_HOVER.with(|h| *h.borrow()), selected_open(ui)) } else { (None, None) };
    let key = (shell.clone(), cfg.bar_style.clone(), cfg.palette, hover, show_open, (w, h));
    if MOCK_DRAWN.with(|d| d.borrow()[target as usize].as_ref() == Some(&key)) {
        return;
    }
    let request = crate::shell::mock::Request {
        target,
        config: cfg.clone(),
        shell,
        w,
        h,
        monitor_w,
        wallpaper: None,
        outline: hover.map(|(x, y)| (x as f32, y as f32)),
        show_open,
    };
    if PAINTER.with(|p| p.borrow().as_ref().map(|paint| paint(ui, request)).is_some()) {
        MOCK_DRAWN.with(|d| d.borrow_mut()[target as usize] = Some(key));
    }
}

/// The picture of one edge on its own: `only` is its band's widgets.
fn one_edge(cfg: &Config, side: Side, only: Vec<crate::model::bar_widgets::Widget>) -> crate::model::shell_config::ShellSettings {
    use crate::model::shell_config::EdgeState;
    let mut shell = cfg.shell_settings();
    let thickness = edge_px(cfg, side);
    shell.edges.iter_mut().for_each(|e| (e.state, e.widgets) = (EdgeState::Off, Vec::new()));
    let e = &mut shell.edges[side as usize];
    (e.state, e.thickness, e.widgets) = (EdgeState::Band, Some(thickness), only);
    shell
}

/// The Style card's strip: the top bar with its own widgets, 640 logical pixels long, drawn twice life size.
fn strip_request(ui: &ConfigWindow, cfg: &Config) {
    let top = cfg.shell_settings().edge(Side::Top).widgets.clone();
    let shell = one_edge(cfg, Side::Top, top);
    let h = (edge_px(cfg, Side::Top) as u32 * 2).max(2);
    draw(ui, Target::Strip, cfg, shell, (1280, h), 640);
}

/// The inspector's preview: `w` alone on its edge, in that edge's form, centred in its zone.
fn widget_request(ui: &ConfigWindow, cfg: &Config, w: &crate::model::bar_widgets::Widget) {
    // As much of the edge as the widget itself takes, if the picture of the monitor has told it.
    let vertical = matches!(w.edge, Side::Left | Side::Right);
    let at = usize::try_from(ui.get_widget_selected()).ok().and_then(|i| crate::model::shell_config::locate(&cfg.shell_settings().edges.map(|e| e.widgets), i));
    let long = MOCK_HITS.with(|h| {
        let (hits, pw) = &*h.borrow();
        let k = ui.get_shell_monitor_w() as f32 / (*pw).max(1) as f32;
        hits.iter().find(|h| Some((h.side as usize, h.index)) == at).map(|h| if vertical { h.at.h() } else { h.at.w() } * k)
    });
    let long = (long.unwrap_or(280.0) + 160.0).clamp(220.0, 640.0) as u32 * 2;
    let mut w = w.clone();
    (w.enabled, w.zone) = (true, crate::model::bar_widgets::Zone::Center);
    let px = edge_px(cfg, w.edge) as u32 * 2;
    let size = if vertical { (px, long) } else { (long, px) };
    draw(ui, Target::Widget, cfg, one_edge(cfg, w.edge, vec![w.clone()]), size, size.0 / 2);
}

/// An edge's thickness in logical pixels as it is drawn: the file's, else the style's own.
fn edge_px(cfg: &Config, side: Side) -> f64 {
    use crate::model::shell_config::{EdgeState, BAR_WIDTH_DEFAULT, RIM_DEFAULT};
    let s = cfg.worn();
    let e = s.edge(side);
    match (e.state, side) {
        (EdgeState::Rim, _) => e.thickness.unwrap_or(RIM_DEFAULT),
        // An off edge reads as the band it would be: the file's thickness stays on the page.
        (EdgeState::Band | EdgeState::Off, Side::Left | Side::Right) => e.thickness.or(cfg.frame.skin.band(side)).unwrap_or(BAR_WIDTH_DEFAULT),
        (EdgeState::Band | EdgeState::Off, _) => e.thickness.or(cfg.frame.skin.band(side)).unwrap_or(crate::model::bar_style::preset_height(s.preset)),
    }
}

/// One style token as its row shows it; `old` is the row it replaces, whose options model is kept
/// when equal so the row stays untouched.
fn token_data(key: String, t: &crate::model::bar_style::Token, v: &crate::model::bar_style::TokenVal, old: Option<TokenData>) -> TokenData {
    use crate::model::bar_style::{TokenKind, TokenVal};
    let mut d = TokenData { key: key.into(), label: t.label.into(), note: t.note.into(), ..TokenData::default() };
    match (t.kind, v) {
        (TokenKind::Switch, TokenVal::Flag(b)) => {
            d.kind = 0;
            d.checked = *b;
        }
        (TokenKind::Whole(lo, hi, unit), TokenVal::Num(n)) => {
            d.kind = 1;
            d.minimum = lo as f32;
            d.maximum = hi as f32;
            d.value = *n as f32;
            d.unit = unit.into();
        }
        (TokenKind::Choice(words), TokenVal::Word(w)) => {
            d.kind = 2;
            d.options = match old {
                Some(o) if o.options.iter().eq(words.iter().map(|w| SharedString::from(*w))) => o.options,
                _ => ModelRc::new(VecModel::from(words.iter().map(|w| SharedString::from(*w)).collect::<Vec<_>>())),
            };
            d.current = words.iter().position(|x| x == w).map_or(-1, |i| i as i32);
        }
        _ => {
            d.kind = 3;
            d.text = v.shown().into();
        }
    }
    d
}

/// A look token's value from what a control sent: a word, a number, a flag or a colour as typed.
fn look_value(t: &crate::model::bar_style::Token, text: &str) -> Option<crate::model::bar_style::TokenVal> {
    use crate::model::bar_style::{Tint, TokenKind, TokenVal};
    Some(match t.kind {
        TokenKind::Choice(words) => TokenVal::Word(words.iter().find(|w| w.eq_ignore_ascii_case(text.trim()))?),
        TokenKind::Whole(..) => TokenVal::Num(text.trim().parse().ok()?),
        TokenKind::Switch => TokenVal::Flag(text.trim().parse().ok()?),
        TokenKind::Tint => TokenVal::Tint(Tint::parse(text)?),
    })
}

/// The three zone columns and the editor, for the monitor chosen above them.
const ZONE_WORDS: [&str; 3] = ["left", "center", "right"];

fn bar_widgets_view(ui: &ConfigWindow) {
    use crate::model::bar_widgets::{self as bw, Monitors};
    use crate::model::shell_config::SIDES;
    let Some((cfg, outputs)) = BAR_SHOWN.with(|b| b.borrow().clone()) else { return };
    let list = cfg.shell_settings().flat();
    let filter = usize::try_from(ui.get_bar_monitor()).ok().and_then(|i| i.checked_sub(1)).and_then(|i| outputs.get(i));
    let here = |w: &bw::Widget| match filter {
        None => true,
        Some(o) => w.monitors.includes(o.key.as_deref().unwrap_or(""), &o.name, o.primary),
    };
    let drawers = cfg.shell_settings().drawers;
    let edges: Vec<EdgeData> = SIDES
        .iter()
        .map(|&side| {
            let rows: Vec<WidgetData> = list
                .iter()
                .enumerate()
                .filter(|(_, w)| w.edge == side && here(w))
                .map(|(i, w)| WidgetData {
                    index: i as i32,
                    title: w.kind.title().into(),
                    zone: ZONE_WORDS[w.zone as usize].into(),
                    enabled: w.enabled,
                    zone_i: w.zone as i32,
                    rank: 0,
                    glyph: kind_glyph(w.kind).into(),
                    hint: w.kind.hidden_when().into(),
                })
                .collect();
            let rows_enabled = rows.iter().filter(|w| w.enabled).count();
            let mut counts = [0; 3];
            let rows: Vec<WidgetData> = rows
                .into_iter()
                .map(|w| {
                    let z = w.zone_i as usize;
                    counts[z] += 1;
                    WidgetData { rank: counts[z] - 1, ..w }
                })
                .collect();
            let e = cfg.shell_settings().edge(side).clone();
            let word = side.word();
            let waiting = if e.state == crate::model::shell_config::EdgeState::Rim { rows_enabled } else { 0 };
            EdgeData {
                px: edge_px(&cfg, side) as i32,
                waiting: waiting as i32,
                title: format!("{}{} edge", word[..1].to_uppercase(), &word[1..]).into(),
                side: word.into(),
                state: e.state as i32,
                thickness: e.thickness.map(|t| t.to_string()).unwrap_or_default().into(),
                hides: e.auto_hide,
                slots: ModelRc::new(VecModel::from({
                    let mut by_zone = rows.clone();
                    by_zone.sort_by_key(|w| w.zone_i);
                    by_zone
                })),
                widgets: ModelRc::new(VecModel::from(rows)),
                rows: (0..3).map(|z| counts[z] + drawers.iter().filter(|d| d.on && d.edge == side && d.zone as usize == z).count() as i32).max().unwrap_or(0),
                counts: ModelRc::new(VecModel::from(counts.to_vec())),
                zones: strings(zone_names(side).map(String::from).to_vec()),
            }
        })
        .collect();
    sync(ui.get_edges(), edges, |m| ui.set_edges(m));
    library(ui, &list, &drawers);
    mock_chips(ui);
    mock_request(ui, &cfg, &here);
    strip_request(ui, &cfg);
    let mut monitors: Vec<String> = vec!["all".into(), "primary".into()];
    monitors.extend(outputs.iter().map(|o| o.key.clone().unwrap_or_else(|| o.name.clone())));
    let sel = usize::try_from(ui.get_widget_selected()).ok().filter(|i| *i < list.len());
    if let Some(w) = sel.map(|i| &list[i]) {
        let spelled = w.monitors.spelled();
        if w.monitors != Monitors::All && w.monitors != Monitors::Primary && !monitors.contains(&spelled) {
            monitors.push(spelled.clone());
        }
        ui.set_widget_kind(bw::KINDS.iter().position(|k| *k == w.kind).map_or(-1, |i| i as i32));
        ui.set_widget_zone(w.zone as i32);
        ui.set_widget_edge(w.edge as i32);
        ui.set_widget_enabled(w.enabled);
        ui.set_widget_monitors(monitors.iter().position(|m| *m == spelled).map_or(0, |i| i as i32));
        let choices = bw::action_choices();
        let actions: Vec<i32> = w
            .on
            .iter()
            .map(|a| a.map_or(0, |a| choices.iter().position(|c| *c == bw::spell_action(a)).map_or(0, |i| i as i32)))
            .collect();
        ui.set_widget_actions(ModelRc::new(VecModel::from(actions)));
        ui.set_widget_label(w.label.clone().into());
        ui.set_widget_icon(w.icon.clone().into());
        ui.set_widget_command(w.command.clone().into());
        widget_page(ui, &cfg, w);
    } else {
        ui.set_widget_selected(-1);
    }
    zone_page(ui, &cfg);
    ui.set_widget_monitors_options(ModelRc::new(VecModel::from(monitors.into_iter().map(SharedString::from).collect::<Vec<_>>())));
}

/// What the three zones of an edge are called there.
fn zone_names(side: Side) -> [&'static str; 3] {
    if matches!(side, Side::Left | Side::Right) { ["Top", "Middle", "Bottom"] } else { ["Left", "Centre", "Right"] }
}

/// A widget kind's glyph in the builder (Segoe Fluent Icons and Segoe MDL2 Assets both have it).
fn kind_glyph(k: crate::model::bar_widgets::Kind) -> &'static str {
    use crate::model::bar_widgets::Kind::*;
    match k {
        Workspaces => "\u{E8A9}",
        Floats => "\u{E8A7}",
        Layer => "\u{E81E}",
        Deaf => "\u{E7BA}",
        Shelf => "\u{E7B8}",
        Clock => "\u{E823}",
        Media => "\u{E8D6}",
        Sysmon => "\u{E9D9}",
        Keyboard => "\u{E765}",
        QuickSettings => "\u{E767}",
        Actions => "\u{ECA5}",
        Power => "\u{E7E8}",
        Custom => "\u{E756}",
        Logo => "\u{E71D}",
        FocusedTitle => "\u{E8D2}",
        Tray => "\u{E70E}",
        Status => "\u{E701}",
        Tasks => "\u{E7C4}",
        Weather => "\u{E753}",
        Dashboard => "\u{F246}",
        Notifications => "\u{EA8F}",
    }
}

/// **The builder's library**: every widget kind on its shelf, then the drawers, each with how many stand already.
fn library(ui: &ConfigWindow, list: &[crate::model::bar_widgets::Widget], drawers: &[crate::model::shell_config::Drawer; 6]) {
    use crate::model::bar_widgets::{KINDS, SHELVES};
    let head = |h: &str| LibraryData { heading: h.to_uppercase().into(), kind: -1, drawer: -1, ..Default::default() };
    let mut rows = Vec::new();
    for (n, shelf) in SHELVES.iter().enumerate() {
        rows.push(head(shelf));
        rows.extend(KINDS.iter().enumerate().filter(|(_, k)| k.shelf() == n).map(|(i, k)| LibraryData {
            kind: i as i32,
            drawer: -1,
            title: k.title().into(),
            about: k.about().into(),
            glyph: kind_glyph(*k).into(),
            placed: list.iter().filter(|w| w.kind == *k).count() as i32,
            ..Default::default()
        }));
    }
    rows.push(head("Drawers"));
    const GLYPHS: [&str; 6] = ["\u{F246}", "\u{E721}", "\u{E7E8}", "\u{E767}", "\u{EA8F}", "\u{E90F}"];
    rows.extend(crate::model::shell_config::DRAWERS.iter().enumerate().map(|(i, name)| {
        let row = settings::entries().iter().find(|e| e.id == format!("frame.{name}")).expect("a drawer has its row");
        LibraryData { kind: -1, drawer: i as i32, title: row.label.into(), about: row.note.into(), glyph: GLYPHS[i].into(), placed: drawers[i].on as i32, ..Default::default() }
    }));
    sync(ui.get_library(), rows, |m| ui.set_library(m));
}

/// The skins as their tiles draw them.
fn skin_tiles(cfg: &Config) -> Vec<SkinData> {
    use crate::model::skin::{Skin, SKINS};
    SKINS
        .iter()
        .map(|k| {
            let (ground, ink, accent, second) = match k {
                Skin::Amber | Skin::Glass => (cfg.palette.background, 0xF5_F6_F8, cfg.palette.accent, config::mix(cfg.palette.accent, 0xFF_FF_FF, 0.4)),
                k => {
                    let c = k.colours();
                    (if *k == Skin::Showcase { 0x74_34_3A } else { c.ground }, c.ink, c.accent, c.second)
                }
            };
            SkinData { word: k.word().into(), title: k.title().into(), ground: rgb(ground), ink: rgb(ink), accent: rgb(accent), second: rgb(second), form: *k as i32 }
        })
        .collect()
}

/// What the zone page shows of the selected zone: its title, and per button the action it has,
/// the default and whether the file's own differs from it.
fn zone_page(ui: &ConfigWindow, cfg: &Config) {
    use crate::model::bar_widgets as bw;
    let Some((side, z)) = usize::try_from(ui.get_zone_selected()).ok().and_then(|at| Some((*crate::model::shell_config::SIDES.get(at / 3)?, at % 3))) else {
        ui.set_zone_selected(-1);
        return;
    };
    let choices = bw::action_choices();
    let index = |a: Option<crate::model::actions::Action>| a.map_or(0, |a| choices.iter().position(|c| *c == bw::spell_action(a)).map_or(0, |i| i as i32));
    let (now, default) = (cfg.shell_settings().edge(side).zones[z], crate::model::shell_config::default_zones(side)[z]);
    let rows: Vec<ZoneRow> = (0..5)
        .map(|b| ZoneRow {
            label: titled(&bw::BUTTON_WORDS[b].replace('-', " ")).into(),
            current: index(now[b]),
            note: default[b].map_or("No default".to_string(), |a| format!("Default: {}", bw::spell_action(a))).into(),
            own: now[b] != default[b],
        })
        .collect();
    ui.set_zone_title(format!("{} edge · {}", titled(side.word()), zone_names(side)[z].to_lowercase()).into());
    ui.set_zone_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_zone_action_options(ModelRc::new(VecModel::from(
        choices.into_iter().map(|a| SharedString::from(if a.is_empty() { "(none)".to_string() } else { a })).collect::<Vec<_>>(),
    )));
}

/// A file word as a label: its first letter capital.
fn titled(word: &str) -> String {
    word[..1].to_uppercase() + &word[1..]
}

/// What the widget page shows of `w`: its kind's settings, its variant, each overridable token
/// with whose value it is, and the widget as drawn.
fn widget_page(ui: &ConfigWindow, cfg: &Config, w: &crate::model::bar_widgets::Widget) {
    use crate::model::bar_style as bs;
    use crate::model::bar_widgets::{self as bw, Kind, Zone};
    let vertical = matches!(w.edge, Side::Left | Side::Right);
    let zone = match (w.zone, vertical) {
        (Zone::Left, true) => "top",
        (Zone::Center, true) => "middle",
        (Zone::Right, true) => "bottom",
        (z, false) => z.word(),
    };
    let side = w.edge.word();
    ui.set_widget_title(format!("{} - {}{} edge, {zone} zone", w.kind.title(), side[..1].to_uppercase(), &side[1..]).into());
    ui.set_widget_hint(w.kind.hidden_when().into());
    ui.set_widget_has_panel(w.kind.panel().is_some());
    widget_request(ui, cfg, w);
    let old = ui.get_widget_options();
    let options: Vec<TokenData> = bw::options(w.kind).enumerate().map(|(n, o)| option_data(o, &w.option(o.key), old.row_data(n))).collect();
    sync(old, options, |m| ui.set_widget_options(m));
    ui.set_widget_open_options(ModelRc::new(VecModel::from(
        bw::OPEN_WORDS.iter().map(|m| SharedString::from(titled(m))).collect::<Vec<_>>(),
    )));
    ui.set_widget_open(w.open_mode() as i32);
    ui.set_widget_custom(w.kind == Kind::Custom);
    let look = bw::look_of(&cfg.bar_style, w);
    let rows: Vec<TokenData> = bw::OVERRIDABLE
        .iter()
        .filter(|n| bw::takes(w.kind, n))
        .filter_map(|n| bs::token(n))
        .map(|t| {
            let mut d = token_data(t.name.to_string(), t, &(t.get)(&look), None);
            d.own = w.look.contains_key(t.name);
            d
        })
        .collect();
    ui.set_widget_looks(ModelRc::new(VecModel::from(rows)));
}

/// One option of a widget's kind as its row shows it.
fn option_data(o: &crate::model::bar_widgets::Opt, now: &str, old: Option<TokenData>) -> TokenData {
    use crate::model::bar_widgets::Ask;
    let mut d = TokenData { key: o.key.into(), label: o.label.into(), note: o.note.into(), ..TokenData::default() };
    match o.ask {
        Ask::Switch => d.checked = now == "true",
        Ask::Number(lo, hi, unit) => (d.kind, d.minimum, d.maximum, d.value, d.unit) = (1, lo as f32, hi as f32, now.parse().unwrap_or(0.0), unit.into()),
        Ask::Choice(words) => {
            d.kind = 2;
            d.options = match old {
                Some(o) if o.options.iter().eq(words.iter().map(|w| SharedString::from(*w))) => o.options,
                _ => strings(words.iter().map(|w| w.to_string()).collect()),
            };
            d.current = words.iter().position(|w| *w == now).map_or(-1, |i| i as i32);
        }
    }
    d
}

/// Where a drop landed on the diagram: the edge and zone (indices) and `rank`, the place among the
/// zone's shown widgets.
#[derive(Clone, Copy)]
struct DropAt {
    edge: i32,
    zone: i32,
    rank: i32,
}

/// One widget-list edit through the door; on an edge that is not a band yet (`state`: 0 off, 1 rim,
/// 2 band) it first makes it one (canvas 03).
fn door_on(send: &impl Fn(Intent), side: Side, state: i32, op: crate::model::shell_config::WidgetEdit) {
    let op = (crate::model::shell_config::WIDGETS, Value::Widget(op));
    match settings::table_id(&format!("shell.{}.state", side.word())) {
        Some(id) if state != 2 => send(Intent::EditAll(vec![(id, Value::Chosen("band")), op])),
        _ => send(Intent::Edit(op.0, op.1)),
    }
}

thread_local! {
    /// Where the window was before the builder took the monitor: its corner and size, physical px.
    static BEFORE_STUDIO: std::cell::Cell<Option<(slint::PhysicalPosition, slint::PhysicalSize)>> = const { std::cell::Cell::new(None) };
}

/// **The builder opens large**: the window takes nine tenths of the work area of the monitor it is on, and goes back
/// to where it was when the builder is left. A window already larger stays as it is.
fn studio(ui: &ConfigWindow, open: bool) {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let w = ui.window();
    if !open {
        // Nothing stays chosen for the page's small picture.
        ui.set_widget_selected(-1);
        ui.set_drawer_selected(-1);
        ui.set_zone_selected(-1);
        if let Some((at, size)) = BEFORE_STUDIO.take() {
            w.set_size(size);
            w.set_position(at);
        }
        bar_widgets_view(ui);
        return;
    }
    let Some(h) = hwnd_of(ui) else { return };
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool() {
        return;
    }
    let r = info.rcWork;
    let (rw, rh) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
    let size = slint::PhysicalSize::new(rw * 9 / 10, rh * 9 / 10);
    let now = w.size();
    if now.width >= size.width && now.height >= size.height {
        return;
    }
    BEFORE_STUDIO.set(Some((w.position(), now)));
    w.set_size(size);
    w.set_position(slint::PhysicalPosition::new(r.left + (rw / 20) as i32, r.top + (rh / 20) as i32));
}

/// A drop on the diagram (a widget's move or a kind's insert) as one edit through the door; on an
/// edge that is not a band yet it first makes it one (canvas 03). `leaving` is how many places the
/// widget itself takes off the target's count when it stands before the drop.
fn drop_edit(
    ui: &ConfigWindow,
    l: &[crate::model::bar_widgets::Widget],
    at: DropAt,
    leaving: impl Fn(Side, usize) -> usize,
    build: impl Fn(Side, crate::model::bar_widgets::Zone, Option<usize>) -> crate::model::shell_config::WidgetEdit,
    send: &impl Fn(Intent),
) {
    use crate::model::bar_widgets::ZONES;
    use crate::model::shell_config::SIDES;
    let (Some(&side), Some(&zone)) = (SIDES.get(at.edge as usize), ZONES.get(at.zone as usize)) else { return };
    let shown = ui.get_edges();
    let Some(target) = shown.row_data(at.edge as usize) else { return };
    let before = target.widgets.iter().find(|w| w.zone_i == at.zone && w.rank == at.rank).map(|w| w.index as usize);
    let position = before.map(|b| (0..b).filter(|&k| l.get(k).is_some_and(|w| w.edge == side)).count() - leaving(side, b));
    ui.set_widget_selected(-1);
    door_on(send, side, target.state, build(side, zone, position));
}

thread_local! {
    /// What the mock's Undo toast sends: the edit that puts back what the last drag-off removed.
    static MOCK_UNDO: RefCell<Option<Intent>> = const { RefCell::new(None) };
}

/// Shows (or, with `None`, clears) the Undo toast and keeps the edit its button sends.
fn stash_undo(ui: &ConfigWindow, undo: Option<(String, Intent)>) {
    ui.set_undo_line(undo.as_ref().map_or("", |(line, _)| line.as_str()).into());
    MOCK_UNDO.with(|u| *u.borrow_mut() = undo.map(|(_, i)| i));
}

/// The Top bar section's own callbacks: every one ends as the whole widget list, or a button press,
/// through the one edit door.
fn wire_bar(ui: &ConfigWindow, send: impl Fn(Intent) + Clone + 'static) {
    use crate::model::bar_widgets::{self as bw, Zone};
    let list = || BAR_SHOWN.with(|b| b.borrow().as_ref().map(|(c, _)| c.shell_settings().flat())).unwrap_or_default();
    let weak = ui.as_weak();
    ui.on_studio_toggled(move |open| {
        if let Some(ui) = weak.upgrade() {
            studio(&ui, open);
        }
    });
    let weak = ui.as_weak();
    ui.on_widget_pick(move |i| {
        let Some(ui) = weak.upgrade() else { return };
        // The rail follows to the edge it stands on.
        if let Some(w) = usize::try_from(i).ok().and_then(|i| list().get(i).cloned()) {
            ui.set_rail_edge(w.edge as i32);
        }
        ui.set_widget_selected(i);
        ui.set_drawer_selected(-1);
        ui.set_zone_selected(-1);
        bar_widgets_view(&ui);
    });
    // An empty zone picked on the preview: its bindings show, nothing else is selected.
    let weak = ui.as_weak();
    ui.on_zone_pick(move |edge, zone| {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_zone_selected(edge * 3 + zone);
        ui.set_widget_selected(-1);
        ui.set_drawer_selected(-1);
        bar_widgets_view(&ui);
    });
    // One binding of the selected zone: an edit of its key through the door; a reset writes the default.
    let zone_key = |weak: &slint::Weak<ConfigWindow>, button: i32| {
        let ui = weak.upgrade()?;
        let at = usize::try_from(ui.get_zone_selected()).ok()?;
        let (side, zone) = (crate::model::shell_config::SIDES.get(at / 3)?, bw::ZONE_WORDS.get(at % 3)?);
        let word = bw::BUTTON_WORDS.get(usize::try_from(button).ok()?)?;
        Some((crate::model::shell_config::static_key(&format!("shell.{}.{zone}-{word}", side.word()))?, *side, at % 3, button as usize))
    };
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_zone_field(move |button, action| {
        if let Some((key, ..)) = zone_key(&weak, button) {
            s(Intent::Edit(key, Value::Text(action.to_string())));
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_zone_reset(move |button| {
        if let Some((key, side, zone, button)) = zone_key(&weak, button) {
            let default = crate::model::shell_config::default_zones(side)[zone][button];
            s(Intent::Edit(key, Value::Text(default.map(bw::spell_action).unwrap_or_default())));
        }
    });
    let weak = ui.as_weak();
    ui.on_drawer_pick(move |d| {
        let Some(ui) = weak.upgrade() else { return };
        ui.set_drawer_selected(d);
        ui.set_widget_selected(-1);
        ui.set_zone_selected(-1);
        bar_widgets_view(&ui);
    });
    let weak = ui.as_weak();
    ui.on_bar_filter(move || {
        if let Some(ui) = weak.upgrade() {
            bar_widgets_view(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.on_shell_sized(move |w| {
        if let Some(ui) = weak.upgrade() {
            if MOCK_SHOWN_W.with(|s| s.replace(w)) != w {
                bar_widgets_view(&ui);
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_mock_hit(move |x, y| match weak.upgrade() {
        // -2: the painter has told no boxes yet (the mock falls back to an even split).
        Some(ui) if MOCK_HITS.with(|h| !h.borrow().0.is_empty()) => hit_at(&ui, x, y).map_or(-1, |t| t.0),
        _ => -2,
    });
    let weak = ui.as_weak();
    ui.on_mock_hovered(move |x, y| {
        if let Some(ui) = weak.upgrade() {
            mock_hover(&ui, x, y);
        }
    });
    let s = send.clone();
    ui.on_widget_field(move |i, field, value| {
        let Ok(i) = usize::try_from(i) else { return };
        if let Some(v) = bw::edit_field(&list(), i, &field, &value) {
            s(Intent::Edit("bar.widgets", Value::Widgets(v)));
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    // A kind added from a row's button goes to its default place (the top edge's right zone), through
    // the same door as a drop on the diagram; an edge that is not a band becomes one.
    ui.on_widget_add(move |k| {
        use crate::model::shell_config::WidgetEdit;
        let Some(&kind) = usize::try_from(k).ok().and_then(|k| bw::KINDS.get(k)) else { return };
        let Some(cfg) = BAR_SHOWN.with(|b| b.borrow().as_ref().map(|(c, _)| c.clone())) else { return };
        let (side, zone) = (Side::Top, Zone::Right);
        let op = WidgetEdit::Insert { kind, edge: side, zone, position: None };
        let mut after = cfg.clone();
        if let (Some(ui), true) = (weak.upgrade(), settings::edit(&mut after, crate::model::shell_config::WIDGETS, &Value::Widget(op.clone()))) {
            let flat = after.shell_settings().flat();
            if let Some(at) = flat.iter().rposition(|w| w.kind == kind && w.edge == side && w.zone == zone) {
                ui.set_widget_selected(at as i32);
            }
        }
        door_on(&s, side, cfg.shell_settings().edge(side).state as i32, op);
    });
    // The `hide-taskbar` warning's action: a Tasks widget at the bottom edge's centre, the edge a band.
    let s = send.clone();
    ui.on_tasks_add(move || {
        use crate::model::shell_config::WidgetEdit;
        let Some(cfg) = BAR_SHOWN.with(|b| b.borrow().as_ref().map(|(c, _)| c.clone())) else { return };
        let (edge, zone) = (Side::Bottom, Zone::Center);
        let op = WidgetEdit::Insert { kind: crate::model::bar_widgets::Kind::Tasks, edge, zone, position: None };
        door_on(&s, edge, cfg.shell_settings().edge(edge).state as i32, op);
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_widget_remove(move |i| {
        let Ok(i) = usize::try_from(i) else { return };
        if let Some(ui) = weak.upgrade() {
            ui.set_widget_selected(-1);
        }
        s(Intent::Edit(crate::model::shell_config::WIDGETS, Value::Widget(crate::model::shell_config::WidgetEdit::Remove(i))));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    // A drag on the diagram ends as one move through the edit door; a drop on an edge that is
    // not a band first makes it one (canvas 03). `rank` counts the shown widgets of the zone.
    ui.on_widget_drop(move |i, edge, zone, rank| {
        use crate::model::shell_config::WidgetEdit;
        let Ok(i) = usize::try_from(i) else { return };
        if let Some(ui) = weak.upgrade() {
            stash_undo(&ui, None);
            let l = list();
            // The place after the widget has left its old one.
            let leaving = |side: Side, b: usize| usize::from(l.get(i).is_some_and(|w| w.edge == side) && i < b);
            drop_edit(&ui, &l, DropAt { edge, zone, rank }, leaving, |edge, zone, position| WidgetEdit::Move { index: i, edge, zone, position }, &s);
        }
    });
    // The widget page: each control is one edit of the selected widget through the edit door.
    let door = |s: &(dyn Fn(Intent) + 'static), op| s(Intent::Edit(crate::model::shell_config::WIDGETS, Value::Widget(op)));
    let selected = |weak: &slint::Weak<ConfigWindow>| weak.upgrade().and_then(|ui| usize::try_from(ui.get_widget_selected()).ok());
    use crate::model::shell_config::WidgetEdit;
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_widget_look(move |key, text| {
        let Some(index) = selected(&weak) else { return };
        let token = crate::model::bar_style::token(&key).filter(|t| bw::OVERRIDABLE.contains(&t.name));
        if let Some((t, value)) = token.and_then(|t| Some((t, look_value(t, &text)?))) {
            door(&s, WidgetEdit::SetOverride { index, token: t.name, value });
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_widget_look_reset(move |key| {
        let (Some(index), Some(token)) = (selected(&weak), bw::OVERRIDABLE.iter().find(|n| **n == key.as_str())) else { return };
        door(&s, WidgetEdit::ClearOverride { index, token });
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_widget_reset(move || {
        if let Some(index) = selected(&weak) {
            door(&s, WidgetEdit::Reset(index));
        }
    });
    let s2 = send.clone();
    ui.on_widgets_reset(move || door(&s2, WidgetEdit::ResetAll));
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_widget_option(move |key, value| {
        let kind = selected(&weak).and_then(|i| list().get(i).map(|w| w.kind));
        let known = kind.and_then(|k| bw::options(k).find(|o| o.key == key.as_str()));
        if let (Some(index), Some(o)) = (selected(&weak), known) {
            door(&s, WidgetEdit::SetOption { index, key: o.key, value: value.to_string() });
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_widget_open_pick(move |i| {
        let open = usize::try_from(i).ok().and_then(|i| bw::OPEN_WORDS.get(i)).and_then(|w| bw::Open::parse(w));
        if let (Some(index), Some(open)) = (selected(&weak), open) {
            door(&s, WidgetEdit::SetOpen { index, open });
        }
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_widget_insert(move |k, edge, zone, rank| {
        use crate::model::shell_config::WidgetEdit;
        let (Some(&kind), Some(ui)) = (usize::try_from(k).ok().and_then(|k| bw::KINDS.get(k)), weak.upgrade()) else { return };
        stash_undo(&ui, None);
        drop_edit(&ui, &list(), DropAt { edge, zone, rank }, |_, _| 0, |edge, zone, position| WidgetEdit::Insert { kind, edge, zone, position }, &s);
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    // A widget dragged off the monitor goes; Cancel brings it back like any other edit.
    ui.on_widget_drag_off(move |i| {
        use crate::model::shell_config::{WidgetEdit, WIDGETS};
        let Ok(i) = usize::try_from(i) else { return };
        let before = list();
        if let Some(ui) = weak.upgrade() {
            ui.set_widget_selected(-1);
            let title = before.get(i).map_or("widget", |w| w.kind.title());
            // Undo puts the whole list back, the widget with its look: one step.
            stash_undo(&ui, Some((format!("Removed {title}."), Intent::Edit("bar.widgets", Value::Widgets(before.clone())))));
        }
        s(Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::Remove(i))));
    });
    // A drawer dragged onto an edge zone, or off the monitor; the drag is the control for the
    // drawer's switch, edge and zone keys.
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_drawer_place(move |d, edge, zone| {
        use crate::model::shell_config::{WidgetEdit, DRAWERS_KINDS, SIDES, WIDGETS};
        let (Some(&drawer), Some(&edge), Some(&zone)) = (
            usize::try_from(d).ok().and_then(|d| DRAWERS_KINDS.get(d)),
            usize::try_from(edge).ok().and_then(|e| SIDES.get(e)),
            usize::try_from(zone).ok().and_then(|z| bw::ZONES.get(z)),
        ) else {
            return;
        };
        if let Some(ui) = weak.upgrade() {
            stash_undo(&ui, None);
        }
        s(Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::PlaceDrawer { drawer, edge, zone })));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_drawer_remove(move |d| {
        use crate::model::shell_config::{WidgetEdit, DRAWERS_KINDS, WIDGETS};
        let Some(d) = usize::try_from(d).ok().filter(|d| *d < DRAWERS_KINDS.len()) else { return };
        let Some(cfg) = BAR_SHOWN.with(|b| b.borrow().as_ref().map(|(c, _)| c.clone())) else { return };
        let was = cfg.shell_settings().drawers[d];
        if let Some(ui) = weak.upgrade() {
            let back = WidgetEdit::PlaceDrawer { drawer: DRAWERS_KINDS[d], edge: was.edge, zone: was.zone };
            let label = ui.get_drawers().row_data(d).map_or_else(Default::default, |r| r.label);
            stash_undo(&ui, Some((format!("Removed {label}."), Intent::Edit(WIDGETS, Value::Widget(back)))));
        }
        s(Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::RemoveDrawer(DRAWERS_KINDS[d]))));
    });
    let (s, weak) = (send.clone(), ui.as_weak());
    ui.on_mock_undo(move || {
        if let Some(ui) = weak.upgrade() {
            if let Some(back) = MOCK_UNDO.with(|u| u.borrow_mut().take()) {
                s(back);
            }
            stash_undo(&ui, None);
        }
    });
    let s = send;
    ui.on_bar_button(move |id| {
        if let Some(id) = settings::table_id(&id) {
            s(Intent::Edit(id, Value::Pressed));
        }
    });
}

// ------------------------------------------------------- the Shell section (caelestia-shell)

fn shell_tab(ui: &ConfigWindow, snap: &Snapshot) {
    let cfg = &snap.config;
    let settled = cfg.shell_settings().drawers;
    let drawers: Vec<DrawerData> = crate::model::shell_config::DRAWERS
        .iter()
        .zip(settled)
        .enumerate()
        .map(|(n, (name, d))| {
            let row = settings::entries().iter().find(|e| e.id == format!("frame.{name}")).expect("a drawer has its row");
            DrawerData {
                name: (*name).into(),
                label: row.label.into(),
                note: row.note.into(),
                on: d.on,
                edge: d.edge as i32,
                zone: d.zone as i32,
                rank: settled[..n].iter().filter(|o| o.on && o.edge == d.edge && o.zone == d.zone).count() as i32,
                hovers: matches!(*name, "dashboard" | "osd" | "utilities"),
                trigger: d.trigger as i32,
                area_offset: d.trigger_area.0.to_string().into(),
                area_length: d.trigger_area.1.to_string().into(),
                delay: d.hover_delay.map(|n| n.to_string()).unwrap_or_default().into(),
            }
        })
        .collect();
    sync(ui.get_drawers(), drawers, |m| ui.set_drawers(m));
    ui.set_shell_hover_delay(cfg.shell_settings().hover_delay.to_string().into());
    ui.set_shell_hover_grace(cfg.shell_settings().hover_grace.to_string().into());
    // The Shell card's tiles are not knobs: its sliders are the shell scale, then the corner rounding and smoothing.
    let mut shell = knobs(settings::SHELL, cfg);
    shell.retain(|k| k.key == "frame.scale");
    shell.extend(knobs(settings::FRAME, cfg));
    sync(ui.get_shell_knobs(), shell, |m| ui.set_shell_knobs(m));
    sync(ui.get_behaviour_knobs(), knobs(settings::BEHAVIOUR, cfg), |m| ui.set_behaviour_knobs(m));
    // A row keeps its options' model while they are the same words: they are the table's own.
    sync(ui.get_word_knobs(), words(ui.get_word_knobs(), settings::BY_ITSELF, cfg), |m| ui.set_word_knobs(m));
    ui.set_frame_units(choice_index("frame.units", cfg));
    ui.set_frame_skin(choice_index("frame.skin", cfg));
    sync(ui.get_skins(), skin_tiles(cfg), |m| ui.set_skins(m));
    ui.set_shell_desk(cfg.shell_settings().desk);
    ui.set_weather_location(cfg.frame.weather_location.as_str().into());
    ui.set_avatar(cfg.frame.avatar.as_str().into());
    show_tray(ui, cfg, &crate::shell::tray_host::icons());
}

/// **The Tray icons card** (`.scratch/frame-fixes/spec.md` §4): the mode, every icon `icons`
/// holds with its program's switches, and every listed program not among them. Public so a
/// headless test can hand it icons; [`show`] hands it the frame's tray host's.
pub fn show_tray(ui: &ConfigWindow, cfg: &Config, icons: &[crate::shell::tray_host::TrayIcon]) {
    use crate::model::tray_place::{entry, join, listed, name, program, toggle, with};
    let tray = &cfg.frame.tray;
    let entries: Vec<String> = icons.iter().map(|i| entry(&i.exe, &i.id)).collect();
    let siblings = |e: &str| -> Vec<String> { entries.iter().filter(|x| program(x) == program(e)).cloned().collect() };
    let flipped = |list: &[String], e: &str| join(&toggle(list, e, &siblings(e))).into();
    let rows: Vec<TrayIconData> = icons
        .iter()
        .filter(|i| !i.hidden)
        .map(|i| {
            let program = name(&i.exe);
            let e = entry(&i.exe, &i.id);
            TrayIconData {
                tip: i.tip.lines().next().unwrap_or("").trim().into(),
                icon: i
                    .bgra
                    .as_ref()
                    .map(|(w, h, px)| {
                        // Premultiplied BGRA, as the frame draws it, to Slint's RGBA.
                        let mut px = px.to_vec();
                        px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                        slint::Image::from_rgba8_premultiplied(slint::SharedPixelBuffer::clone_from_slice(&px, *w, *h))
                    })
                    .unwrap_or_default(),
                pinned: listed(&tray.pinned, &e),
                hidden: listed(&tray.hidden, &e),
                pin_flipped: flipped(&tray.pinned, &e),
                hide_flipped: flipped(&tray.hidden, &e),
                program: program.into(),
            }
        })
        .collect();
    let present = entries.clone();
    let absent: Vec<TrayAbsentData> = tray
        .absent(&present)
        .into_iter()
        .map(|n| TrayAbsentData {
            pinned: tray.pinned.contains(&n),
            hidden: tray.hidden.contains(&n),
            pin_forgotten: join(&with(&tray.pinned, &n, false)).into(),
            hide_forgotten: join(&with(&tray.hidden, &n, false)).into(),
            program: n.into(),
        })
        .collect();
    sync(ui.get_tray_icons(), rows, |m| ui.set_tray_icons(m));
    sync(ui.get_tray_absent(), absent, |m| ui.set_tray_absent(m));
}

const GAP: &str = "layout.gap";
const ACCENT: &str = "appearance.accent";
const MASK_VK: &str = "keyboard.mask-vk";

/// **Where each preview's key sits** in the knob and token rows the window holds, so a preview
/// reads its value by key and not by the row's place in the table.
fn preview_at(ui: &ConfigWindow) {
    let knob = |m: ModelRc<KnobData>, key: &str| m.iter().position(|k| k.key == key).map_or(-1, |i| i as i32);
    let token = |key: &str| ui.get_bar_tokens().iter().position(|t| t.key == key).map_or(-1, |i| i as i32);
    ui.set_preview_at(PreviewAt {
        ring: knob(ui.get_ring_knobs(), "appearance.ring"),
        tab_strip: knob(ui.get_chrome_knobs(), "appearance.tab-strip"),
        bar_shape: token("bar.shape"),
        bar_theme: token("bar.theme"),
        bar_radius: token("bar.radius"),
        bar_pill_radius: token("bar.pill-radius"),
        shell_scale: knob(ui.get_shell_knobs(), "frame.scale"),
        shelf_hold: knob(ui.get_shelf_knobs(), "shelf.open-on-hold"),
        overview_zoom: knob(ui.get_overview_knobs(), "layout.overview-zoom"),
    });
}

fn swatch(c: u32) -> SwatchData {
    SwatchData { color: rgb(c), hex: format!("#{c:06X}").into() }
}

/// **A card's plain rows, made from the settings table**: every switch and slider on
/// `card`, in table order, with the table's label and note. The masking key is not one -
/// it is a capture button of its own.
fn knobs(card: &str, cfg: &Config) -> Vec<KnobData> {
    settings::entries()
        .iter()
        .filter(|e| e.card == card && e.id != MASK_VK)
        .filter_map(|e| {
            let Row::Key(kind @ (Kind::Switch | Kind::Pixels | Kind::Number | Kind::Whole(_))) = e.row else {
                return None;
            };
            let (minimum, maximum, value) = slider(e.id, cfg);
            // Greyed only for a missing widget: its note names the kind, the button adds one.
            let missing = settings::needs_widget(e.id).filter(|k| !cfg.shell_settings().placed(*k));
            let kind_at = |k: crate::model::bar_widgets::Kind| crate::model::bar_widgets::KINDS.iter().position(|x| *x == k).map_or(-1, |i| i as i32);
            Some(KnobData {
                key: e.id.into(),
                label: e.label.into(),
                note: missing.map_or(e.note.to_string(), |k| format!("needs a {} widget", k.title())).into(),
                enabled: missing.is_none(),
                needs: missing.map_or(SharedString::new(), |k| k.title().into()),
                needs_kind: missing.map_or(-1, kind_at),
                // The taskbar hidden with nothing in its place: minimized windows are out of reach.
                warn: (e.id == "frame.hide-taskbar" && cfg.frame.hide_taskbar && !cfg.shell_settings().placed(crate::model::bar_widgets::Kind::Tasks))
                    .then_some("Minimized windows cannot be reached")
                    .unwrap_or_default()
                    .into(),
                switch: kind == Kind::Switch,
                checked: settings::value_of(cfg, e.id) == Some(Val::Flag(true)),
                value,
                minimum,
                maximum,
                decimals: kind.decimals(),
                unit: kind.unit().into(),
            })
        })
        .collect()
}

/// The settings of `card` that are a word of several or a typed line, in table order.
fn words(old: ModelRc<WordData>, card: &str, cfg: &Config) -> Vec<WordData> {
    settings::entries()
        .iter()
        .filter(|e| e.card == card)
        .filter_map(|e| {
            let options: &[&str] = match e.row {
                Row::Key(Kind::Choice(o)) => o,
                Row::Key(Kind::Line) => &[],
                _ => return None,
            };
            let value = settings::value_of(cfg, e.id).map_or(String::new(), |v| v.shown().to_string());
            let kept = old.iter().find(|w| w.key == e.id).map(|w| w.options);
            Some(WordData {
                key: e.id.into(),
                label: e.label.into(),
                note: e.note.into(),
                current: options.iter().position(|o| *o == value).map_or(-1, |i| i as i32),
                options: kept.unwrap_or_else(|| ModelRc::new(VecModel::from(options.iter().map(|o| SharedString::from(*o)).collect::<Vec<_>>()))),
                value: value.into(),
            })
        })
        .collect()
}

/// The colour rows of one card, from the settings table. A row's swatches are kept from `old`
/// when they did not change.
fn colour_rows(old: ModelRc<ColourData>, card: &str, snap: &Snapshot) -> Vec<ColourData> {
    let cfg = &snap.config;
    settings::entries()
        .iter()
        .filter(|e| e.card == card && e.row == Row::Key(Kind::Colour))
        .enumerate()
        .map(|(i, e)| {
            let fresh: Vec<SwatchData> = settings::role_swatches(e.id).into_iter().map(swatch).collect();
            let swatches = match old.row_data(i) {
                Some(o) if o.swatches.iter().eq(fresh.iter().cloned()) => o.swatches,
                _ => ModelRc::new(VecModel::from(fresh)),
            };
            let system = (e.id == ACCENT).then_some(snap.system_accent).flatten();
            ColourData {
                key: e.id.into(),
                label: e.label.into(),
                note: e.note.into(),
                current: shown(e.id, cfg).into(),
                swatches,
                has_system: system.is_some(),
                system: system.map(swatch).unwrap_or_default(),
            }
        })
        .collect()
}

/// The markup numbers the preset axes in [`PresetAxis::ALL`] order.
fn axis_of(n: i32) -> Option<PresetAxis> {
    // 3 is the bar's boards, hovered on the Top bar section; they are no Presets-card axis.
    if n == 3 {
        return Some(PresetAxis::Bar);
    }
    PresetAxis::ALL.get(usize::try_from(n).ok()?).copied()
}

fn presets(tiles: impl Iterator<Item = PresetData>) -> ModelRc<PresetData> {
    ModelRc::new(VecModel::from(tiles.collect::<Vec<_>>()))
}

/// A list of rows brought up to `rows`: the changed rows alone when the count holds, so the
/// repeater keeps every row's element (and a focused field its caret); the whole list
/// when a row came or went.
fn sync<T: Clone + PartialEq + 'static>(old: ModelRc<T>, rows: Vec<T>, set: impl FnOnce(ModelRc<T>)) {
    if old.row_count() != rows.len() {
        return set(ModelRc::new(VecModel::from(rows)));
    }
    for (i, row) in rows.into_iter().enumerate() {
        if old.row_data(i).as_ref() != Some(&row) {
            old.set_row_data(i, row);
        }
    }
}

/// [`sync`] for a list inside a row: `old` itself, brought up to `rows`, or a new list when
/// a row came or went.
fn kept<T: Clone + PartialEq + 'static>(old: ModelRc<T>, rows: Vec<T>) -> ModelRc<T> {
    let mut list = old.clone();
    sync(old, rows, |m| list = m);
    list
}

fn strings(list: Vec<String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(list.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

/// A slider's scale and value. A file may hold a value past the declared scale; the scale
/// stretches, the value stays.
fn slider(id: &str, cfg: &Config) -> (f32, f32, f32) {
    let v = match settings::value_of(cfg, id) {
        Some(Val::Num(n)) => n as f32,
        _ => 0.0,
    };
    let (lo, hi) = settings::contain_slider(settings::slider_bounds(id), v);
    (lo, hi, v)
}

fn shown(id: &str, cfg: &Config) -> String {
    settings::value_of(cfg, id).map(|v| v.shown()).unwrap_or_default()
}

/// Where the live value sits in the key's list of choices; `-1` when it is none of them.
fn choice_index(id: &str, cfg: &Config) -> i32 {
    let live = shown(id, cfg);
    settings::kind_of(id).and_then(|k| k.choices().iter().position(|n| *n == live)).map_or(-1, |i| i as i32)
}

fn cycle_words(cfg: &Config) -> Vec<String> {
    cfg.width_cycle.iter().map(|p| settings::width_word(*p).to_string()).collect()
}

/// Sets a list of words once; the same words again leave the model (and its repeater) be.
fn set_words(old: ModelRc<SharedString>, words: &[&str], set: impl FnOnce(ModelRc<SharedString>)) {
    if old.iter().ne(words.iter().map(|w| SharedString::from(*w))) {
        set(ModelRc::new(VecModel::from(words.iter().map(|w| SharedString::from(*w)).collect::<Vec<_>>())));
    }
}

fn rgb(c: u32) -> Color {
    Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}
fn hide(ui: &ConfigWindow) {
    // Hiding deactivates, and `WM_ACTIVATE` would say so too; lowered here as well because
    // a flag left standing would kill every chord in the program.
    keyboard::set_ours_foreground(false);
    let _ = ui.hide();
    retire();
}

/// Where the window was left: its tab, its place and size, whether it filled the screen.
type Left = (i32, slint::PhysicalPosition, slint::PhysicalSize, bool);

/// **A closed window is taken down, not kept hidden**: Slint goes on running a hidden window's timers and
/// asking for frames no one paints - 300 wake-ups a second for as long as the program ran, measured after
/// one look at the Shelf page - and its tree is tens of megabytes. Nothing is lost: what is edited lives in
/// the session, on the pump. On the loop's next turn, for a caller stands in one of its callbacks.
fn retire() {
    slint::Timer::single_shot(Duration::ZERO, || {
        let gone = UI.with(|slot| slot.borrow_mut().take_if(|ui| !ui.window().is_visible()));
        let Some(ui) = gone else { return };
        READY.store(false, Ordering::SeqCst);
        OWNER.store(0, Ordering::SeqCst);
        SHOWN.with(|s| *s.borrow_mut() = None);
        PAINTER.with(|p| *p.borrow_mut() = None);
        let w = ui.window();
        LEFT.set(Some((ui.get_tab(), w.position(), w.size(), w.is_maximized())));
    });
}

/// A window made again stands where the last one was left, if a monitor is still there.
fn stand_as_left(ui: &ConfigWindow) {
    let Some((tab, at, size, maximized)) = LEFT.get() else { return };
    ui.set_tab(tab);
    if maximized {
        ui.window().set_maximized(true);
    } else if !unsafe { MonitorFromPoint(POINT { x: at.x + size.width as i32 / 2, y: at.y + 16 }, MONITOR_DEFAULTTONULL) }.is_invalid() {
        ui.window().set_size(size);
        ui.window().set_position(at);
    }
}

// ------------------------------------------------------------------------- the thread

/// Raised once the window exists and [`publish`] may post into its event loop.
static READY: AtomicBool = AtomicBool::new(false);
/// The newest snapshot. The UI thread reads it on start and on every post, so a
/// snapshot published before the window existed is not lost.
static LATEST: Mutex<Option<Snapshot>> = Mutex::new(None);
static INTENTS: Mutex<Vec<Intent>> = Mutex::new(Vec::new());

thread_local! {
    /// The window, owned by the UI thread (a Slint component is not `Send`).
    static UI: RefCell<Option<ConfigWindow>> = const { RefCell::new(None) };
    /// The snapshot last shown. A record press is the whole list with one thing changed,
    /// so it is computed against the records exactly as the model sent them - a slot the
    /// file left unsaid stays unsaid, a monitor not connected stays named.
    static SHOWN: RefCell<Option<Snapshot>> = const { RefCell::new(None) };
    static LEFT: std::cell::Cell<Option<Left>> = const { std::cell::Cell::new(None) };
}

/// **Open the window, or bring it forward.** Called from the tray on the pump thread.
/// The shared UI thread ([`ui_thread`]) makes the window, unless it is up.
pub fn open() -> bool {
    ui_thread::post(|| match UI.with(|slot| slot.borrow().is_some()) {
        true => bring_forward(),
        false => create(),
    })
}

/// **Pump -> UI.** Called after every applied intent, and once at startup.
pub fn publish(snap: Snapshot) {
    *lock(&LATEST) = Some(snap);
    if READY.load(Ordering::SeqCst) {
        let _ = slint::invoke_from_event_loop(refresh);
    }
}

/// **UI -> pump.** Everything the window said since the last call.
pub fn drain() -> Vec<Intent> {
    std::mem::take(&mut *lock(&INTENTS))
}

/// One intent into the queue [`drain`] empties, and the pump's doorbell rung - the window's
/// own way in, and the way a shell act's answer comes back.
pub fn post(intent: Intent) {
    lock(&INTENTS).push(intent);
    overlay::wake();
}

fn create() {
    let ui = match ConfigWindow::new() {
        Ok(ui) => ui,
        Err(e) => {
            log::Log::open(&log::data_dir(), "manager")
                .line(&format!("configurator: window not created ({e})"));
            return;
        }
    };
    wire(&ui, post);
    install_mock_painter();
    stand_as_left(&ui);
    UI.with(|slot| *slot.borrow_mut() = Some(ui));
    READY.store(true, Ordering::SeqCst);
    refresh();
    bring_forward();
}

fn refresh() {
    let Some(snap) = lock(&LATEST).clone() else {
        return;
    };
    UI.with(|slot| {
        if let Some(ui) = slot.borrow().as_ref() {
            show(ui, &snap);
        }
    });
}

fn bring_forward() {
    UI.with(|slot| {
        if let Some(ui) = slot.borrow().as_ref() {
            let _ = ui.show();
        }
    });
    // The native window exists only after the event loop has turned at least once past
    // `show`, so the HWND is asked for from there, a few times at most.
    activate(10);
}

fn activate(tries: u32) {
    let hwnd = UI.with(|slot| slot.borrow().as_ref().and_then(hwnd_of));
    let Some(hwnd) = hwnd else {
        if tries > 0 {
            slint::Timer::single_shot(Duration::from_millis(16), move || activate(tries - 1));
        }
        return;
    };
    OWNER.store(hwnd.0 as isize, Ordering::SeqCst);
    unsafe {
        // Idempotent for the same (proc, id) pair, so every open may call it.
        let _ = SetWindowSubclass(hwnd, Some(on_message), 1, 0);
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        // The tray click was this process's input, so the foreground may be taken.
        let _ = SetForegroundWindow(hwnd);
        // An activation that happened before the subclass existed was not heard.
        keyboard::set_ours_foreground(GetForegroundWindow() == hwnd);
    }
}

fn hwnd_of(ui: &ConfigWindow) -> Option<HWND> {
    let handle = ui.window().window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

/// **The window's activation, told by the window** - heard through a subclass of the one
/// Slint's winit backend made.
unsafe extern "system" fn on_message(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(on_message), 1) };
    }
    if msg == WM_ACTIVATE {
        keyboard::set_ours_foreground((w.0 & 0xFFFF) as u32 != WA_INACTIVE);
    }
    DefSubclassProc(hwnd, msg, w, l)
}

// --------------------------------------------------------------- the colour picker

/// The window's HWND once it exists - the colour picker's owner. Written on the UI thread.
static OWNER: AtomicIsize = AtomicIsize::new(0);
/// One picker at a time: a second "More..." while one is open does nothing.
static PICKING: AtomicBool = AtomicBool::new(false);

/// **"More...": the system colour picker** (`configurator-port/07`), opened for `role` at
/// `initial`, the role's swatches preloaded as its custom colours. Called by the pump.
///
/// `ChooseColorW` is modal and pumps its own loop, so it runs on a thread of its own: the
/// pump must not stall the window manager, and the UI thread must keep drawing (a modal
/// loop inside winit's event handler would hold every Slint event until it returns). The
/// configurator is the dialog's owner - that is what keeps the picker in front of it and
/// the configurator disabled while it is open (ticket 07, *Verify first*). The answer comes
/// back the way every act of the window does: an `Edit` on the intent queue.
pub fn pick_colour(role: &'static str, initial: u32) {
    if PICKING.swap(true, Ordering::SeqCst) {
        return;
    }
    let owner = OWNER.load(Ordering::SeqCst);
    let spawned = std::thread::Builder::new()
        .name("colour-picker".into())
        .spawn(move || {
            let picked = choose_colour(HWND(owner as *mut _), initial, &settings::role_swatches(role));
            PICKING.store(false, Ordering::SeqCst);
            if let Some(c) = picked {
                lock(&INTENTS).push(Intent::Edit(role, Value::Text(format!("#{c:06X}"))));
                overlay::wake();
            }
        })
        .is_ok();
    if !spawned {
        PICKING.store(false, Ordering::SeqCst);
    }
}

/// `0xRRGGBB` in and out; `COLORREF`'s `0x00BBGGRR` inside - [`overlay::bgr`] is its own inverse.
fn choose_colour(owner: HWND, initial: u32, customs: &[u32]) -> Option<u32> {
    let mut slots = [COLORREF(overlay::bgr(0x00FF_FFFF)); 16];
    for (slot, c) in slots.iter_mut().zip(customs) {
        *slot = COLORREF(overlay::bgr(*c));
    }
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: COLORREF(overlay::bgr(initial)),
        lpCustColors: slots.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    unsafe { ChooseColorW(&mut cc) }.as_bool().then(|| overlay::bgr(cc.rgbResult.0))
}

/// **Windows' accent colour** (`DwmGetColorizationColor`), for the accent's "System"
/// swatch. Read by the pump as it publishes, so a changed Windows accent shows at the
/// next snapshot. `None` when DWM does not answer.
pub fn system_accent() -> Option<u32> {
    let (mut colour, mut opaque) = (0u32, windows::core::BOOL(0));
    // `0xAARRGGBB`: without the alpha byte it is already this program's order.
    unsafe { DwmGetColorizationColor(&mut colour, &mut opaque) }.ok().map(|()| colour & 0x00FF_FFFF)
}

/// **The desktop wallpaper as pixels** (`0x00RRGGBB`), shrunk to 64x64 - enough for
/// [`settings::palette_from_pixels`], which only counts colours. With no picture set, or
/// one WIC cannot decode, the desktop's solid colour as a one-pixel picture.
// ponytail: one picture - SPI_GETDESKWALLPAPER's - even when each monitor has its own;
// IDesktopWallpaper per monitor if that ever matters.
pub fn wallpaper_pixels() -> Vec<u32> {
    wallpaper_picture().unwrap_or_else(|| vec![overlay::bgr(unsafe { GetSysColor(COLOR_DESKTOP) })])
}

/// **Which picture is on the desktop, and when it was last written** - equal twice running
/// means the wallpaper did not change. The path alone is not enough: a slideshow rewrites
/// the same `TranscodedWallpaper` file. `None` with a solid colour or no answer.
pub fn wallpaper_stamp() -> Option<(Vec<u16>, Option<std::time::SystemTime>)> {
    let path = wallpaper_path()?;
    let name = String::from_utf16_lossy(&path[..path.iter().position(|&c| c == 0)?]);
    Some((path.to_vec(), std::fs::metadata(name).and_then(|m| m.modified()).ok()))
}

fn wallpaper_path() -> Option<[u16; 260]> {
    let mut path = [0u16; 260];
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            path.len() as u32,
            Some(path.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
    }
    (path[0] != 0).then_some(path)
}

fn wallpaper_picture() -> Option<Vec<u32>> {
    const SIDE: u32 = 64;
    let (_, _, bytes) = wallpaper_bgra(|_, _| (SIDE, SIDE))?;
    Some(bytes.chunks_exact(4).map(|p| (p[2] as u32) << 16 | (p[1] as u32) << 8 | p[0] as u32).collect())
}

/// **The desktop wallpaper as opaque BGRA**, scaled to whatever `size` picks from its own
/// width and height. `None` with a solid colour or a picture WIC cannot decode.
pub fn wallpaper_bgra(size: impl FnOnce(u32, u32) -> (u32, u32)) -> Option<(u32, u32, Vec<u8>)> {
    let path = wallpaper_path()?;
    unsafe {
        // WIC is free-threaded; whichever apartment this thread already has will do.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let decoder = wic
            .CreateDecoderFromFilename(PCWSTR(path.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut fw, mut fh) = (0, 0);
        frame.GetSize(&mut fw, &mut fh).ok()?;
        let (w, h) = size(fw, fh);
        let (w, h) = (w.max(1), h.max(1));
        let scaler = wic.CreateBitmapScaler().ok()?;
        scaler.Initialize(&frame, w, h, WICBitmapInterpolationModeFant).ok()?;
        let converter = wic.CreateFormatConverter().ok()?;
        // PBGRA, not BGR: the fourth byte is then a real 255, which Direct2D draws as opaque.
        converter
            .Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)
            .ok()?;
        let mut bytes = vec![0u8; (w * h * 4) as usize];
        converter.CopyPixels(std::ptr::null(), w * 4, &mut bytes).ok()?;
        Some((w, h, bytes))
    }
}

// ------------------------------------------------------------------- the clipboard

/// **Copy as TOML's other half** (`configurator-port/10`): `text` onto the clipboard as
/// `CF_UNICODETEXT`, the format every other program reads pasted text as. Called by the
/// pump. `false` when the clipboard was not ours to open.
pub fn copy_text(text: &str) -> bool {
    const CF_UNICODETEXT: u32 = 13;
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let mut ok = false;
        if let Ok(global) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) {
            let at = GlobalLock(global) as *mut u16;
            if !at.is_null() {
                std::ptr::copy_nonoverlapping(units.as_ptr(), at, units.len());
                let _ = GlobalUnlock(global);
                // The clipboard owns the memory once this succeeds.
                ok = SetClipboardData(CF_UNICODETEXT, Some(HANDLE(global.0))).is_ok();
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
