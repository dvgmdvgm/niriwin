//! **The configurator seam** (`configurator-port/03`): the snapshot the window is fed and the
//! intents it answers with, both pure data in the model.
//!
//! A [`Session`] is the model half the pump keeps - the config as last saved and what has
//! been touched since. Every assertion goes in through [`Session::apply`] and comes out
//! through [`Session::snapshot`]; no widget, no Win32, no sleep.

use niriwin::model::config::Config;
use niriwin::model::configurator::{Effect, Intent, PresetView, Session};
use niriwin::model::settings::{apply_preset, contrast_lines, palette_from_pixels, palette_presets, PresetAxis, Value};

fn gap(n: &str) -> Intent {
    Intent::Edit("layout.gap", Value::Text(n.to_string()))
}

#[test]
fn a_fresh_snapshot_is_clean_and_carries_the_config() {
    let cfg = Config::default();
    let session = Session::new(&cfg);
    let snap = session.snapshot(&cfg);
    assert_eq!(snap.dirty, 0);
    assert_eq!(snap.status, "All edits saved");
    assert_eq!(snap.config, cfg);
}

#[test]
fn an_edit_applies_live_and_the_next_snapshot_carries_it_and_counts_it() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);

    let effect = session.apply(&mut cfg, &gap("24"));
    assert!(effect.changed, "a gap edit is live");
    assert!(!effect.save);

    let snap = session.snapshot(&cfg);
    assert_eq!(snap.config.gap, 24.0);
    assert_eq!(snap.dirty, 1);
    assert_eq!(snap.status, "1 unsaved edits");
}

#[test]
fn a_refused_value_changes_nothing_and_counts_nothing() {
    let mut cfg = Config::default();
    let before = cfg.clone();
    let mut session = Session::new(&cfg);

    let effect = session.apply(&mut cfg, &gap("-3"));
    assert!(!effect.changed);
    assert_eq!(cfg, before);
    assert_eq!(session.snapshot(&cfg).dirty, 0);
}

#[test]
fn apply_saves_what_is_live_and_the_strip_goes_clean() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &gap("24"));

    let effect = session.apply(&mut cfg, &Intent::Apply);
    assert!(effect.save, "Apply writes the file");
    assert!(!effect.changed, "saving changes nothing live");
    let snap = session.snapshot(&cfg);
    assert_eq!(snap.dirty, 0);
    assert_eq!(snap.config.gap, 24.0, "the saved value stays live");
}

#[test]
fn apply_and_save_and_close_on_a_clean_session_write_nothing() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    assert!(!session.apply(&mut cfg, &Intent::Apply).save);
    assert!(!session.apply(&mut cfg, &Intent::SaveAndClose).save);
}

#[test]
fn cancel_restores_the_last_saved_config_live() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &gap("24"));
    session.apply(&mut cfg, &Intent::SaveAndClose);
    session.apply(&mut cfg, &gap("40"));

    let effect = session.apply(&mut cfg, &Intent::Cancel);
    assert!(effect.changed, "the restore is applied live");
    assert!(!effect.save);
    let snap = session.snapshot(&cfg);
    assert_eq!(snap.config.gap, 24.0, "back to the last save, not to the defaults");
    assert_eq!(snap.dirty, 0);
}

#[test]
fn closing_the_window_keeps_the_unsaved_edit() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &gap("24"));

    let effect = session.apply(&mut cfg, &Intent::Closed);
    assert!(!effect.changed && !effect.save);
    let snap = session.snapshot(&cfg);
    assert_eq!(snap.config.gap, 24.0);
    assert_eq!(snap.dirty, 1);
}

// ------------------------------------------------------------ the presets (ticket 05)
//
// `ApplyPreset` / `PreviewPreset` / `RevertPreset` over the pure preset functions ticket 01
// moved into the model: a press writes the axis through the one edit door and stashes a
// Revert, a hover repaints without editing, and the snapshot says what is detected and what
// can be reverted.

const PALETTE: PresetAxis = PresetAxis::Palette;
const NORD: usize = 1;
const GRUVBOX: usize = 2;

#[test]
fn a_preset_press_writes_its_axis_live_counts_its_keys_and_offers_a_revert() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    assert_eq!(session.snapshot(&cfg).preset(PALETTE), PresetView { current: Some(0), revert: false });

    let effect = session.apply(&mut cfg, &Intent::ApplyPreset(PALETTE, NORD));
    assert!(effect.changed && !effect.save);
    assert_eq!(cfg.palette, palette_presets()[NORD].palette);
    let snap = session.snapshot(&cfg);
    assert_eq!(snap.preset(PALETTE), PresetView { current: Some(NORD), revert: true });
    assert!(!snap.preset(PresetAxis::Density).revert, "the other axes have nothing to revert");
    assert!(!snap.preset(PresetAxis::Motion).revert);
    assert_eq!(snap.dirty, 5, "the five palette roles are touched");
}

#[test]
fn revert_puts_the_axis_back_through_the_edit_door_and_is_gone_after() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &Intent::ApplyPreset(PresetAxis::Density, 0));
    assert_eq!(cfg.gap, 4.0);

    let effect = session.apply(&mut cfg, &Intent::RevertPreset(PresetAxis::Density));
    assert!(effect.changed);
    assert_eq!(cfg.gap, Config::default().gap);
    assert_eq!(session.snapshot(&cfg).preset(PresetAxis::Density), PresetView { current: Some(1), revert: false });

    let again = session.apply(&mut cfg, &Intent::RevertPreset(PresetAxis::Density));
    assert!(!again.changed, "nothing left to revert");
}

#[test]
fn a_second_press_on_the_axis_replaces_what_revert_goes_back_to() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &Intent::ApplyPreset(PALETTE, NORD));
    session.apply(&mut cfg, &Intent::ApplyPreset(PALETTE, GRUVBOX));
    session.apply(&mut cfg, &Intent::RevertPreset(PALETTE));
    assert_eq!(cfg.palette, palette_presets()[NORD].palette);
}

#[test]
fn save_and_cancel_each_end_every_revert() {
    for end in [Intent::Apply, Intent::SaveAndClose, Intent::Cancel] {
        let mut cfg = Config::default();
        let mut session = Session::new(&cfg);
        session.apply(&mut cfg, &Intent::ApplyPreset(PALETTE, NORD));
        session.apply(&mut cfg, &Intent::ApplyPreset(PresetAxis::Motion, 2));
        session.apply(&mut cfg, &end);
        let snap = session.snapshot(&cfg);
        for axis in PresetAxis::ALL {
            assert!(!snap.preset(axis).revert, "{end:?} ends the {axis:?} revert");
        }
    }
}

#[test]
fn an_axis_nudged_off_every_preset_is_detected_as_custom() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &Intent::Edit("layout.gap", Value::Text("7".into())));
    assert_eq!(session.snapshot(&cfg).preset(PresetAxis::Density).current, None);
}

#[test]
fn a_palette_hover_repaints_without_editing_and_leaving_restores() {
    let mut cfg = Config::default();
    let before = cfg.clone();
    let mut session = Session::new(&cfg);

    let effect = session.apply(&mut cfg, &Intent::PreviewPreset(Some((PALETTE, GRUVBOX))));
    assert!(effect.repaint && !effect.changed && !effect.save);
    assert_eq!(cfg, before, "a preview edits nothing");
    let snap = session.snapshot(&cfg);
    assert_eq!(snap.dirty, 0);
    assert_eq!(snap.palette, palette_presets()[GRUVBOX].palette, "the window wears the preview");
    assert_eq!(snap.config.palette, before.palette, "the controls still show the live value");
    assert_eq!(session.shown(&cfg).palette, palette_presets()[GRUVBOX].palette, "and so does every surface");

    let left = session.apply(&mut cfg, &Intent::PreviewPreset(None));
    assert!(left.repaint && !left.changed);
    assert_eq!(session.snapshot(&cfg).palette, before.palette);
    assert_eq!(session.shown(&cfg), cfg);
}

/// Story 30: Density and Motion preview on the real windows too - what the surfaces wear is
/// the hovered preset over the live config, never an edit, and leaving puts the live one back.
#[test]
fn density_and_motion_preview_on_the_real_windows_and_leaving_restores() {
    let mut cfg = Config::default();
    let before = cfg.clone();
    let mut session = Session::new(&cfg);
    for (axis, i) in [(PresetAxis::Density, 0), (PresetAxis::Motion, 3)] {
        let effect = session.apply(&mut cfg, &Intent::PreviewPreset(Some((axis, i))));
        assert!(effect.repaint && !effect.changed && !effect.save, "{axis:?} hover repaints and edits nothing");
        let mut want = before.clone();
        apply_preset(axis, i, &mut want);
        assert_ne!(want, before);
        assert_eq!(session.shown(&cfg), want, "{axis:?}: every surface wears the preset");
        assert_eq!(cfg, before, "a preview edits nothing");
        assert_eq!(session.snapshot(&cfg).dirty, 0);

        let left = session.apply(&mut cfg, &Intent::PreviewPreset(None));
        assert!(left.repaint && !left.changed);
        assert_eq!(session.shown(&cfg), cfg, "{axis:?}: leaving restores");
    }
}

#[test]
fn leaving_the_window_ends_a_preview_that_was_showing() {
    for leave in [Intent::Closed, Intent::SaveAndClose, Intent::Cancel] {
        for hover in [(PALETTE, NORD), (PresetAxis::Density, 2), (PresetAxis::Motion, 0)] {
            let mut cfg = Config::default();
            let mut session = Session::new(&cfg);
            session.apply(&mut cfg, &Intent::PreviewPreset(Some(hover)));
            let effect = session.apply(&mut cfg, &leave);
            assert!(effect.repaint, "{leave:?} repaints");
            assert_eq!(session.shown(&cfg), cfg, "{leave:?} restores the live config after {hover:?}");
        }
    }
}

// ---------------------------------------------------------------- from the wallpaper
//
// The shell reads the desktop picture into pixels; the palette is the model's arithmetic,
// and pressing it is a preset press with a palette made on the spot.

/// A picture as the shell hands it over: `n` pixels of `base` and `k` of `spot`, `0x00RRGGBB`.
fn picture(base: u32, n: usize, spot: u32, k: usize) -> Vec<u32> {
    let mut px = vec![base; n];
    px.extend(std::iter::repeat_n(spot, k));
    px
}

fn channels(c: u32) -> (u32, u32, u32) {
    (c >> 16 & 0xFF, c >> 8 & 0xFF, c & 0xFF)
}

fn reads(pal: &niriwin::model::config::Palette) -> bool {
    !contrast_lines(pal).iter().any(|l| l.starts_with("Foreground on background"))
}

#[test]
fn a_dark_wallpaper_gives_a_dark_readable_palette_accented_by_its_colourful_part() {
    // Night-sky navy, with an orange sunset band across a fifth of it.
    let pal = palette_from_pixels(&picture(0x10_18_30, 800, 0xF0_80_20, 200));
    let (r, _, b) = channels(pal.accent);
    assert!(r > b + 60, "the accent is the sunset, not the sky: {:06X}", pal.accent);
    let (br, bg, bb) = channels(pal.background);
    assert!(br + bg + bb < 120, "dark wallpaper, dark background: {:06X}", pal.background);
    assert!(reads(&pal), "{pal:?}");
    assert_ne!(pal.alarm, pal.accent);
}

#[test]
fn a_light_wallpaper_gives_a_light_readable_palette() {
    let pal = palette_from_pixels(&picture(0xF4_EC_D8, 900, 0x30_70_D0, 100));
    let (br, bg, bb) = channels(pal.background);
    assert!(br + bg + bb > 600, "light wallpaper, light background: {:06X}", pal.background);
    let (r, _, b) = channels(pal.accent);
    assert!(b > r + 60, "the accent is the blue: {:06X}", pal.accent);
    assert!(reads(&pal), "{pal:?}");
}

#[test]
fn a_red_accent_moves_the_alarm_off_red() {
    let pal = palette_from_pixels(&picture(0x18_10_10, 800, 0xE0_20_20, 200));
    let (r, g, _) = channels(pal.alarm);
    assert!(g > r / 2, "alarm is not the accent's red: {:06X} vs {:06X}", pal.alarm, pal.accent);
}

#[test]
fn a_grey_or_empty_picture_still_gives_a_readable_palette() {
    for px in [picture(0x80_80_80, 100, 0x20_20_20, 50), Vec::new()] {
        assert!(reads(&palette_from_pixels(&px)));
    }
}

#[test]
fn from_wallpaper_asks_the_shell_to_read_the_picture_and_edits_nothing_itself() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    let effect = session.apply(&mut cfg, &Intent::FromWallpaper);
    assert_eq!(effect, Effect { act: Some(niriwin::model::configurator::Act::ReadWallpaper), ..Effect::default() });
    assert_eq!(cfg, Config::default());
    assert_eq!(session.snapshot(&cfg).dirty, 0);
}

#[test]
fn a_wallpaper_palette_is_written_like_a_preset_and_reverts_like_one() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    let pal = palette_from_pixels(&picture(0x10_18_30, 800, 0xF0_80_20, 200));

    let effect = session.apply(&mut cfg, &Intent::ApplyPalette(pal));
    assert!(effect.changed && !effect.save);
    assert_eq!(cfg.palette, pal);
    let snap = session.snapshot(&cfg);
    assert_eq!(snap.preset(PALETTE), PresetView { current: None, revert: true });
    assert_eq!(snap.dirty, 5, "the five palette roles are touched");

    assert!(session.apply(&mut cfg, &Intent::RevertPreset(PALETTE)).changed);
    assert_eq!(cfg.palette, Config::default().palette);
}

// ------------------------------------------ Appearance, Program, Advanced (tickets 07, 08)
//
// The acts only the shell can carry out - the colour picker, the Startup shortcut, the log,
// the refusal dump, arming the hook - come back as one `Act` on the effect. The model decides
// which intent means which act; the pump only performs it.

use niriwin::model::configurator::Act;

#[test]
fn more_asks_the_shell_for_the_picker_of_a_colour_role_and_nothing_else() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    for role in ["appearance.accent", "appearance.floating-ring"] {
        let effect = session.apply(&mut cfg, &Intent::PickColour(role));
        assert_eq!(effect, Effect { act: Some(Act::PickColour(role)), ..Effect::default() });
    }
    let effect = session.apply(&mut cfg, &Intent::PickColour("layout.gap"));
    assert_eq!(effect, Effect::default(), "not a colour: no picker");
    assert_eq!(session.snapshot(&cfg).dirty, 0, "opening a picker is not an edit");
}

#[test]
fn a_picked_colour_comes_back_as_an_ordinary_edit() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    let effect = session.apply(&mut cfg, &Intent::Edit("appearance.accent", Value::Text("#3080F0".into())));
    assert!(effect.changed);
    assert_eq!(cfg.palette.accent, 0x3080F0);
    assert_eq!(session.snapshot(&cfg).dirty, 1);
}

#[test]
fn the_program_buttons_ask_the_shell_and_touch_neither_the_config_nor_the_count() {
    let mut cfg = Config::default();
    let before = cfg.clone();
    let mut session = Session::new(&cfg);
    for (intent, act) in [
        (Intent::SetAutostart(true), Act::SetAutostart(true)),
        (Intent::SetAutostart(false), Act::SetAutostart(false)),
        (Intent::OpenLog, Act::OpenLog),
        (Intent::DumpRefusals, Act::DumpRefusals),
    ] {
        let effect = session.apply(&mut cfg, &intent);
        assert_eq!(effect, Effect { act: Some(act), ..Effect::default() }, "{intent:?}");
    }
    assert_eq!(cfg, before);
    assert_eq!(session.snapshot(&cfg).dirty, 0, "autostart lives in the Startup folder, not the file");
}

#[test]
fn start_mask_capture_arms_the_hook_and_the_snapshot_says_it_is_waiting() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    assert!(!session.snapshot(&cfg).mask_armed);

    let effect = session.apply(&mut cfg, &Intent::StartMaskCapture);
    assert_eq!(effect, Effect { act: Some(Act::CaptureMask), ..Effect::default() });
    assert!(session.snapshot(&cfg).mask_armed);
}

#[test]
fn a_captured_mask_key_becomes_a_mask_vk_edit_and_a_dirty_entry() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &Intent::StartMaskCapture);

    let effect = session.apply(&mut cfg, &Intent::MaskCaptured(0x91));
    assert!(effect.changed, "live, like any edit");
    assert_eq!(cfg.mask_vk, 0x91);
    let snap = session.snapshot(&cfg);
    assert_eq!(snap.dirty, 1);
    assert!(!snap.mask_armed, "one key, one capture");

    // Cancel puts the saved key back, like any other edit.
    session.apply(&mut cfg, &Intent::Cancel);
    assert_eq!(cfg.mask_vk, Config::default().mask_vk);
}

// ------------------------------------------------ leaving an open capture (ticket 12)

#[test]
fn esc_while_waiting_for_the_masking_key_captures_nothing() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &Intent::StartMaskCapture);

    let effect = session.apply(&mut cfg, &Intent::MaskCaptured(0x1B));
    assert!(!effect.changed, "Esc leaves the capture, it is not a masking key");
    assert_eq!(cfg, Config::default());
    let snap = session.snapshot(&cfg);
    assert!(!snap.mask_armed);
    assert_eq!(snap.dirty, 0);
}

#[test]
fn every_way_out_of_the_window_disarms_the_mask_capture_and_the_chord_recorder() {
    for leave in [Intent::Closed, Intent::SaveAndClose, Intent::Cancel] {
        let mut cfg = Config::default();
        let mut session = Session::new(&cfg);
        session.apply(&mut cfg, &Intent::StartMaskCapture);
        assert_eq!(session.apply(&mut cfg, &leave).act, Some(Act::Disarm), "mask, {leave:?}");
        assert!(!session.snapshot(&cfg).mask_armed, "{leave:?}");
        // A key the hook could still hand in after the close means nothing.
        assert!(!session.apply(&mut cfg, &Intent::MaskCaptured(0x91)).changed, "{leave:?}");
        assert_eq!(cfg.mask_vk, Config::default().mask_vk, "{leave:?}");

        session.apply(&mut cfg, &Intent::StartChordRecord("center-column".into()));
        assert_eq!(session.apply(&mut cfg, &leave).act, Some(Act::Disarm), "chord, {leave:?}");
        assert_eq!(session.snapshot(&cfg).recording, None, "{leave:?}");
    }
    // Apply keeps the window, and keeps the capture waiting.
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &Intent::StartMaskCapture);
    assert_eq!(session.apply(&mut cfg, &Intent::Apply).act, None);
    assert!(session.snapshot(&cfg).mask_armed);
}

#[test]
fn the_snapshot_carries_the_contrast_note_of_the_palette_being_edited() {
    let mut cfg = Config::default();
    cfg.palette.foreground = 0xFFFFFF;
    cfg.palette.background = 0x000000;
    cfg.palette.accent = 0x000000;
    let session = Session::new(&cfg);
    assert!(session.snapshot(&cfg).contrast.is_empty(), "white on black reads");

    cfg.palette.background = 0xF0F0F0;
    let lines = session.snapshot(&cfg).contrast;
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with("Foreground on background is"), "{lines:?}");
}

// ------------------------------------------------------------------ bindings (ticket 09)

mod bindings {
    use niriwin::model::config::{parse_chord, Config};
    use niriwin::model::configurator::{Act, ChordNote, Effect, Intent, Session};
    use niriwin::model::events::Chord;
    use niriwin::model::settings::{binding_lines, effective_bindings, Value, BINDINGS_CHORD};

    fn chord(s: &str) -> Chord {
        parse_chord(s).unwrap_or_else(|| panic!("{s} parses"))
    }

    /// The rail's line for `action`, as the window lists it.
    fn line(cfg: &Config, action: &str) -> String {
        let head = format!("{action} = ");
        binding_lines(cfg).into_iter().find(|l| l.starts_with(&head)).unwrap_or_else(|| panic!("{action} on the rail"))
    }

    fn record(session: &mut Session, cfg: &mut Config, action: &str, c: &str) -> Effect {
        session.apply(cfg, &Intent::StartChordRecord(action.into()));
        session.apply(cfg, &Intent::ChordRecorded(chord(c)))
    }

    fn note(action: &str, text: &str, warn: bool) -> Option<ChordNote> {
        Some(ChordNote { action: action.into(), text: text.into(), warn })
    }

    #[test]
    fn start_chord_record_arms_the_hook_for_that_action_and_the_snapshot_says_so() {
        let mut cfg = Config::default();
        let mut session = Session::new(&cfg);
        assert_eq!(session.snapshot(&cfg).recording, None);

        let effect = session.apply(&mut cfg, &Intent::StartChordRecord("center-column".into()));
        assert_eq!(effect, Effect { act: Some(Act::RecordChord), ..Effect::default() });
        let snap = session.snapshot(&cfg);
        assert_eq!(snap.recording.as_deref(), Some("center-column"));
        assert_eq!(snap.chord_note, None);
        assert_eq!(cfg, Config::default(), "arming edits nothing");
    }

    #[test]
    fn a_recorded_chord_produces_the_binding_edit_the_dirty_entry_and_the_conflict_note() {
        let mut cfg = Config::default();
        let mut session = Session::new(&cfg);

        let effect = record(&mut session, &mut cfg, "center-column", "Ctrl+Alt+F12");
        assert!(effect.changed, "live, like any edit");
        assert_eq!(line(&cfg, "center-column"), "center-column = Ctrl+Alt+F12");
        assert_eq!(effective_bindings(&cfg).action(chord("Win+C")), None, "one action, one chord");
        let snap = session.snapshot(&cfg);
        assert_eq!(snap.dirty, 1);
        assert_eq!(snap.recording, None, "one press, one recording");
        assert_eq!(snap.chord_note, note("center-column", "Ctrl+Alt+F12 was free.", false));

        // Cancel puts the chord back and the note goes with it.
        session.apply(&mut cfg, &Intent::Cancel);
        assert_eq!(line(&cfg, "center-column"), "center-column = Win+C");
        assert_eq!(session.snapshot(&cfg).chord_note, None);
    }

    #[test]
    fn each_conflict_kind_has_its_own_note() {
        let cases = [
            ("toggle-tabbed-mode", "Win+W", "Win+W is what toggle-tabbed-mode already had.", false),
            ("center-column", "Win+W", "Win+W was toggle-tabbed-mode, which has no chord now.", true),
            (
                "center-column",
                "Win+K",
                "Win+K is the shell's: the Windows key belongs to the shell. NiriWin swallows it while it runs.",
                true,
            ),
            ("center-column", "Win+L", "Win+L never reaches NiriWin: Windows takes it before any hook is called.", true),
            ("center-column", "Ctrl+Alt+F12", "Ctrl+Alt+F12 was free.", false),
        ];
        for (action, c, text, warn) in cases {
            let mut cfg = Config::default();
            let mut session = Session::new(&cfg);
            record(&mut session, &mut cfg, action, c);
            assert_eq!(session.snapshot(&cfg).chord_note, note(action, text, warn), "{action} <- {c}");
        }
    }

    /// The press takes the chord over, and the action that had it is left with none - in
    /// the file too, whatever order the file lists them in.
    #[test]
    fn a_stolen_chord_leaves_the_action_that_had_it_with_none_even_when_the_file_names_it_later() {
        let mut cfg = Config::default();
        cfg.binds = vec![
            ("center-column".into(), Some(chord("Win+C"))),
            ("toggle-overview".into(), Some(chord("Ctrl+Alt+O"))),
        ];
        let mut session = Session::new(&cfg);

        record(&mut session, &mut cfg, "center-column", "Ctrl+Alt+O");
        assert_eq!(line(&cfg, "center-column"), "center-column = Ctrl+Alt+O");
        assert_eq!(line(&cfg, "toggle-overview"), "toggle-overview = none");
        assert_eq!(session.snapshot(&cfg).dirty, 2, "two actions changed");
    }

    #[test]
    fn two_actions_rebound_count_as_two_unsaved_edits() {
        let mut cfg = Config::default();
        let mut session = Session::new(&cfg);
        record(&mut session, &mut cfg, "center-column", "Ctrl+Alt+F11");
        record(&mut session, &mut cfg, "toggle-overview", "Ctrl+Alt+F12");
        record(&mut session, &mut cfg, "toggle-overview", "Ctrl+Alt+F10");
        assert_eq!(session.snapshot(&cfg).dirty, 2);
    }

    /// Re-recording (or re-typing) the chord an action already has is no change: nothing
    /// is written, nothing counts, and the note still says what the chord is.
    #[test]
    fn the_chord_an_action_already_has_counts_nothing() {
        let mut cfg = Config::default();
        let mut session = Session::new(&cfg);
        let effect = record(&mut session, &mut cfg, "toggle-tabbed-mode", "Win+W");
        assert!(!effect.changed);
        assert_eq!(cfg, Config::default(), "nothing written");
        let snap = session.snapshot(&cfg);
        assert_eq!(snap.dirty, 0);
        assert_eq!(snap.chord_note, note("toggle-tabbed-mode", "Win+W is what toggle-tabbed-mode already had.", false));

        let typed = Intent::Edit(BINDINGS_CHORD, Value::Bound { action: "toggle-tabbed-mode".into(), chord: "Win+W".into() });
        assert!(!session.apply(&mut cfg, &typed).changed);
        assert_eq!(session.snapshot(&cfg).dirty, 0);

        // Rebound, then recorded again: the second press is no change either.
        record(&mut session, &mut cfg, "center-column", "Ctrl+Alt+F12");
        assert!(!record(&mut session, &mut cfg, "center-column", "Ctrl+Alt+F12").changed);
        assert_eq!(session.snapshot(&cfg).dirty, 1);

        // The edit door itself says "unchanged".
        let mut raw = Config::default();
        let same = Value::Bound { action: "toggle-tabbed-mode".into(), chord: "Win+W".into() };
        assert!(!niriwin::model::settings::edit(&mut raw, BINDINGS_CHORD, &same));
        assert_eq!(raw, Config::default());
    }

    #[test]
    fn esc_while_recording_records_nothing() {
        let mut cfg = Config::default();
        let mut session = Session::new(&cfg);
        let effect = record(&mut session, &mut cfg, "center-column", "Esc");
        assert!(!effect.changed);
        assert_eq!(cfg, Config::default());
        let snap = session.snapshot(&cfg);
        assert_eq!(snap.recording, None);
        assert_eq!(snap.dirty, 0);
        assert_eq!(snap.chord_note, note("center-column", "Nothing recorded.", false));
    }

    #[test]
    fn a_chord_arriving_with_nothing_armed_changes_nothing() {
        let mut cfg = Config::default();
        let mut session = Session::new(&cfg);
        let effect = session.apply(&mut cfg, &Intent::ChordRecorded(chord("Ctrl+Alt+F12")));
        assert_eq!(effect, Effect::default());
        assert_eq!(cfg, Config::default());
    }

    /// Typing a chord into the field is the same edit, with the same note; `none` unbinds;
    /// a spelling that is no chord is refused and counts nothing.
    #[test]
    fn a_typed_chord_goes_through_the_same_door_with_its_note() {
        let mut cfg = Config::default();
        let mut session = Session::new(&cfg);
        let typed = |c: &str| Intent::Edit(BINDINGS_CHORD, Value::Bound { action: "center-column".into(), chord: c.into() });

        assert!(session.apply(&mut cfg, &typed("Win+W")).changed);
        assert_eq!(line(&cfg, "center-column"), "center-column = Win+W");
        assert_eq!(line(&cfg, "toggle-tabbed-mode"), "toggle-tabbed-mode = none");
        assert_eq!(
            session.snapshot(&cfg).chord_note,
            note("center-column", "Win+W was toggle-tabbed-mode, which has no chord now.", true)
        );

        assert!(session.apply(&mut cfg, &typed("none")).changed);
        assert_eq!(line(&cfg, "center-column"), "center-column = none");
        assert_eq!(session.snapshot(&cfg).chord_note, note("center-column", "center-column has no chord now.", false));

        let before = cfg.clone();
        assert!(!session.apply(&mut cfg, &typed("Alt+Banana")).changed);
        assert_eq!(cfg, before);
        assert_eq!(session.snapshot(&cfg).dirty, 2);
    }
}

/// **The Rules tab's half of the seam** (`configurator-port/10`): add, delete and its
/// Undo, Copy as TOML, and what the snapshot says about every rule - its rail row, its
/// panel's values and its locks with their reasons.
mod rules {
    use niriwin::model::config::Config;
    use niriwin::model::configurator::{Act, Effect, Intent, Session};
    use niriwin::model::rule_editor::{
        conditions_edit, CondOp, ConditionRow, RulePanel, OPERATORS, RULE_ACTION,
        RULE_NAME,
    };
    use niriwin::model::rules::{Field, Op};
    use niriwin::model::settings::Value;

    const TWO: &str = r#"
        [[window-rule]]
        name = "browser"
        floating = true
        floating-size = "1200x800"
        match = { exe-equals = 'C:\Apps\firefox.exe', class-not-contains = "Dialog" }

        [[window-rule]]
        open-on-workspace = "web"
        match = { title-contains = "Gmail" }
    "#;

    fn named(at: usize, name: &str) -> Intent {
        Intent::Edit(RULE_NAME, Value::Ruled { index: at, inner: Box::new(Value::Text(name.into())) })
    }

    #[test]
    fn every_rule_has_its_rail_row_and_panel_in_the_snapshot() {
        let cfg = Config::parse(TWO);
        let snap = Session::new(&cfg).snapshot(&cfg);
        assert_eq!(snap.rules.len(), 2);

        let b: &RulePanel = &snap.rules[0];
        assert_eq!(b.title, "browser");
        assert_eq!(b.detail, "floating", "the consequence line, not the executable");
        assert_eq!(b.exe.as_deref(), Some(r"C:\Apps\firefox.exe"));
        assert_eq!(b.action, Some("Float"));
        assert_eq!(b.name, "browser");
        assert_eq!(b.float, ["1200".to_string(), "800".into(), String::new(), String::new()]);
        assert_eq!(
            b.conditions,
            vec![
                ConditionRow { field: 1, operator: 0, needle: r"C:\Apps\firefox.exe".into() },
                ConditionRow { field: 0, operator: 5, needle: "Dialog".into() },
            ],
            "Executable Equals, Class Does not contain"
        );
        assert_eq!(OPERATORS[5], ("Does not contain", Op::Contains, true));

        // No name: the rail says what it catches; the second line is always what it does.
        let g = &snap.rules[1];
        assert_eq!(g.title, r#"title contains "Gmail""#);
        assert_eq!(g.name, "");
        assert_eq!(g.detail, "workspace web");
        assert_eq!(g.exe, None);
        assert_eq!(g.action, None);
    }

    /// A title rule takes an Action like any other: the verdict is latched per window.
    #[test]
    fn a_title_rule_takes_an_action() {
        let mut cfg = Config::parse(TWO);
        let mut session = Session::new(&cfg);
        let action = |w: &str| Intent::Edit(RULE_ACTION, Value::Ruled { index: 1, inner: Box::new(Value::Text(w.into())) });
        for word in ["Tile", "Float", "Exclude"] {
            assert!(session.apply(&mut cfg, &action(word)).changed, "{word} refused on a title rule");
        }
    }

    /// **Story 57's Always band**: Never manage, Floating and Keys to the app are switches
    /// over the same two flags the Action word reads - one truth, shown twice. Exclude
    /// outranks Float in the word; unchecking Floating clears the property (a switch has two
    /// positions, the property three), so a Tile rule's switch reads off.
    #[test]
    fn the_always_switches_and_the_action_word_edit_the_same_flags() {
        let mut cfg = Config::parse(TWO);
        let mut session = Session::new(&cfg);
        let flag = |id: &'static str, on: bool| Intent::Edit(id, Value::Ruled { index: 0, inner: Box::new(Value::Flag(on)) });
        let word = |w: &str| Intent::Edit(RULE_ACTION, Value::Ruled { index: 0, inner: Box::new(Value::Text(w.into())) });
        let seen = |session: &Session, cfg: &Config| session.snapshot(cfg).rules[0].action;
        assert_eq!(seen(&session, &cfg), Some("Float"));

        let steps: [(Intent, Option<&str>); 7] = [
            (flag("rule.exclude", true), Some("Exclude")),
            (flag("rule.exclude", false), Some("Float")),
            (flag("rule.floating", false), None),
            (word("Tile"), Some("Tile")),
            (flag("rule.floating", true), Some("Float")),
            (word("Exclude"), Some("Exclude")),
            (flag("rule.inhibit-binds", true), Some("Exclude")),
        ];
        for (intent, want) in steps {
            assert!(session.apply(&mut cfg, &intent).changed, "{intent:?}");
            assert_eq!(seen(&session, &cfg), want, "after {intent:?}");
        }
        let p = &cfg.rules[0].properties;
        assert!(p.exclude && p.inhibit_binds && p.floating.is_none(), "the flags behind the word");

        // A title rule takes all three alike: its verdict is latched per window.
        let on_title = |id: &'static str, on: bool| Intent::Edit(id, Value::Ruled { index: 1, inner: Box::new(Value::Flag(on)) });
        for id in ["rule.exclude", "rule.floating", "rule.inhibit-binds"] {
            assert!(session.apply(&mut cfg, &on_title(id, true)).changed, "{id} on a title rule");
            assert!(session.apply(&mut cfg, &on_title(id, false)).changed, "{id} cleared");
        }
    }

    #[test]
    fn add_rule_appends_an_empty_rule_and_counts_as_an_edit() {
        let mut cfg = Config::parse(TWO);
        let mut session = Session::new(&cfg);
        let effect = session.apply(&mut cfg, &Intent::AddRule);
        assert_eq!(effect, Effect { changed: true, ..Effect::default() });
        let snap = session.snapshot(&cfg);
        assert_eq!(snap.rules.len(), 3);
        assert_eq!(snap.rules[2].title, "any window");
        assert_eq!(snap.dirty, 1, "Apply must have something to write");
    }

    #[test]
    fn delete_then_undo_puts_the_rule_back_in_place_and_the_snapshot_says_what_undo_would_do() {
        let mut cfg = Config::parse(TWO);
        let original = cfg.clone();
        let mut session = Session::new(&cfg);
        assert_eq!(session.snapshot(&cfg).rule_undo, None);

        assert!(session.apply(&mut cfg, &Intent::DeleteRule(0)).changed);
        let snap = session.snapshot(&cfg);
        assert_eq!(snap.rules.len(), 1);
        // By its conditions, as the retired window worded it - even a named rule.
        let line = format!("Rule deleted: {}.", original.rules[0].describe());
        assert!(line.contains("firefox.exe"), "{line}");
        assert_eq!(snap.rule_undo, Some((0, line)));
        assert_eq!(snap.dirty, 1);

        assert!(session.apply(&mut cfg, &Intent::UndoRuleDelete).changed);
        assert_eq!(cfg.rules, original.rules, "back where it stood");
        assert_eq!(session.snapshot(&cfg).rule_undo, None, "Undo is spent");
        assert!(!session.apply(&mut cfg, &Intent::UndoRuleDelete).changed, "nothing left to undo");
    }

    /// R-03: one edit moves a rule from an index to another; it is counted, spends the
    /// delete Undo, and the file is written in the new order.
    #[test]
    fn moving_a_rule_reorders_counts_dirty_clears_undo_and_is_saved_in_the_new_order() {
        use niriwin::model::rule_editor::{rules_toml, RULE_MOVE};
        let three = format!("{TWO}\n[[window-rule]]\nname = \"terminal\"\nmatch = {{ exe-ends-with = \"wt.exe\" }}\n");
        let mv = |from: usize, to: usize| {
            Intent::Edit(RULE_MOVE, Value::Ruled { index: from, inner: Box::new(Value::Selected(to)) })
        };
        let original = Config::parse(&three);

        // A stashed delete is spent by the move.
        let mut cfg = original.clone();
        let mut session = Session::new(&cfg);
        session.apply(&mut cfg, &Intent::DeleteRule(0));
        assert!(session.snapshot(&cfg).rule_undo.is_some());
        assert!(session.apply(&mut cfg, &mv(1, 0)).changed);
        assert_eq!(session.snapshot(&cfg).rule_undo, None, "a move spends the Undo");

        let mut cfg = original.clone();
        let mut session = Session::new(&cfg);
        assert!(session.apply(&mut cfg, &mv(2, 0)).changed);
        let names: Vec<_> = cfg.rules.iter().map(|r| r.name.clone().unwrap_or_default()).collect();
        assert_eq!(names, ["terminal", "browser", ""]);
        assert_eq!(session.snapshot(&cfg).dirty, 1);
        assert_eq!(Config::parse(&rules_toml(&cfg)).rules, cfg.rules, "saved in the new order");
        assert!(rules_toml(&cfg).find("terminal") < rules_toml(&cfg).find("browser"));

        let before = cfg.clone();
        assert_eq!(session.apply(&mut cfg, &mv(1, 1)), Effect::default(), "its own index is a no-op");
        assert_eq!(session.apply(&mut cfg, &mv(1, 9)), Effect::default(), "past the end is refused");
        assert_eq!(cfg, before);
    }

    #[test]
    fn deleting_a_rule_that_is_not_there_changes_nothing() {
        let mut cfg = Config::parse(TWO);
        let mut session = Session::new(&cfg);
        assert_eq!(session.apply(&mut cfg, &Intent::DeleteRule(7)), Effect::default());
        assert_eq!(session.snapshot(&cfg).rule_undo, None);
        assert_eq!(session.snapshot(&cfg).dirty, 0);
    }

    /// The Undo lives until Save, Cancel or the next rule-shaped act.
    #[test]
    fn the_undo_evaporates_on_apply_cancel_and_the_next_rule_act() {
        for next in [Intent::Apply, Intent::Cancel, Intent::AddRule, named(0, "x")] {
            let mut cfg = Config::parse(TWO);
            let mut session = Session::new(&cfg);
            session.apply(&mut cfg, &Intent::DeleteRule(0));
            session.apply(&mut cfg, &next);
            assert_eq!(session.snapshot(&cfg).rule_undo, None, "{next:?} kept the Undo");
        }
        // A settings edit is not about a rule: the Undo stays.
        let mut cfg = Config::parse(TWO);
        let mut session = Session::new(&cfg);
        session.apply(&mut cfg, &Intent::DeleteRule(1));
        session.apply(&mut cfg, &Intent::Edit("layout.gap", Value::Text("20".into())));
        assert!(session.snapshot(&cfg).rule_undo.is_some());
    }

    #[test]
    fn copy_rules_toml_asks_the_shell_and_changes_nothing() {
        let mut cfg = Config::parse(TWO);
        let before = cfg.clone();
        let mut session = Session::new(&cfg);
        assert_eq!(
            session.apply(&mut cfg, &Intent::CopyRulesToml),
            Effect { act: Some(Act::CopyRulesToml), ..Effect::default() }
        );
        assert_eq!(cfg, before);
        assert_eq!(session.snapshot(&cfg).dirty, 0);
    }

    /// A condition row's edit is the whole list with one row changed; a row past the end
    /// is a new one; a removed row leaves its siblings.
    #[test]
    fn a_condition_edit_is_the_whole_list_with_one_row_changed() {
        let cfg = Config::parse(TWO);
        let rule = &cfg.rules[0];
        let list = |v: Option<Value>| match v {
            Some(Value::Conditions(items)) => items,
            other => panic!("{other:?}"),
        };
        let exe = (Field::Exe, Op::Equals, false, r"C:\Apps\firefox.exe".to_string());
        let dialog = (Field::Class, Op::Contains, true, "Dialog".to_string());

        let set = CondOp::Set { row: 1, field: 0, operator: 3, needle: "Dialog".into() };
        assert_eq!(list(conditions_edit(rule, set)), vec![exe.clone(), (Field::Class, Op::EndsWith, false, "Dialog".into())]);

        let add = CondOp::Set { row: 2, field: 2, operator: 1, needle: "Mozilla".into() };
        assert_eq!(
            list(conditions_edit(rule, add)),
            vec![exe.clone(), dialog.clone(), (Field::Title, Op::Contains, false, "Mozilla".into())]
        );

        assert_eq!(list(conditions_edit(rule, CondOp::Remove(0))), vec![dialog]);

        assert_eq!(conditions_edit(rule, CondOp::Remove(2)), None);
        assert_eq!(conditions_edit(rule, CondOp::Set { row: 3, field: 0, operator: 0, needle: "x".into() }), None);
        assert_eq!(conditions_edit(rule, CondOp::Set { row: 0, field: 3, operator: 0, needle: "x".into() }), None);
        assert_eq!(conditions_edit(rule, CondOp::Set { row: 0, field: 0, operator: 8, needle: "x".into() }), None);
    }
}

/// **Pick Window and its card** (`rules-redesign` R-05, R-06): the crosshair is the shell's and
/// has one job; what a picked window becomes - a rule created from the card, conditions appended to the
/// rule it was armed from - is the model's.
mod pick {
    use niriwin::model::attrs::Identity;
    use niriwin::model::config::Config;
    use niriwin::model::configurator::{Act, Effect, Intent, PickCard, Session};
    use niriwin::model::rule_editor::{RulePanel, OPERATORS};
    use niriwin::model::rules::{Field, Op};

    const RULES: &str = r#"
        [[window-rule]]
        name = "browser"
        floating = true
        match = { exe-equals = 'C:\Apps\firefox.exe' }

        [[window-rule]]
        open-on-workspace = "web"
        match = { title-contains = "Gmail" }
    "#;

    /// A panel's condition rows back in the model's words.
    fn conditions(p: &RulePanel) -> Vec<(Field, Op, bool, String)> {
        p.conditions
            .iter()
            .map(|c| {
                let (_, op, negated) = OPERATORS[c.operator];
                (Field::ALL[c.field], op, negated, c.needle.clone())
            })
            .collect()
    }

    fn firefox() -> Identity {
        Identity {
            class: Some("MozillaWindowClass".into()),
            exe: Some(r"C:\Apps\firefox.exe".into()),
            title: Some("微信 — 聊天 - Mozilla Firefox".into()),
        }
    }

    fn picked(cfg: &mut Config, session: &mut Session, id: Identity) {
        session.apply(cfg, &Intent::StartPick);
        session.apply(cfg, &Intent::Picked(Some(id)));
    }

    fn exe_ends() -> Vec<(Field, Op, bool, String)> {
        vec![(Field::Exe, Op::EndsWith, false, r"\firefox.exe".to_string())]
    }

    #[test]
    fn start_pick_arms_the_crosshair_and_the_snapshot_says_so() {
        let mut cfg = Config::parse(RULES);
        let mut session = Session::new(&cfg);
        assert!(!session.snapshot(&cfg).picking);
        assert_eq!(session.apply(&mut cfg, &Intent::StartPick), Effect { act: Some(Act::Pick), ..Effect::default() });
        let snap = session.snapshot(&cfg);
        assert!(snap.picking);
        assert!(snap.pick_note.is_some_and(|hint| hint.ends_with("Esc cancels.")), "the hint says how out");
    }

    #[test]
    fn a_picked_window_always_lands_as_a_card_with_the_rule_that_already_catches_it() {
        let mut cfg = Config::parse(RULES);
        let before = cfg.clone();
        let mut session = Session::new(&cfg);
        session.apply(&mut cfg, &Intent::StartPick);
        assert_eq!(session.apply(&mut cfg, &Intent::Picked(Some(firefox()))), Effect::default());
        assert_eq!(cfg, before, "a card writes nothing");
        let snap = session.snapshot(&cfg);
        assert!(!snap.picking);
        assert_eq!(snap.dirty, 0);
        assert_eq!(
            snap.picked,
            Some(PickCard {
                id: firefox(),
                link: Some((0, "browser".into())),
            })
        );

        // Cancel, `Esc`, a rule chosen elsewhere: the card makes way for the panel.
        session.apply(&mut cfg, &Intent::CloseReport);
        assert_eq!(session.snapshot(&cfg).picked, None);
    }

    #[test]
    fn a_window_no_rule_catches_has_no_link_and_nothing_under_the_crosshair_says_so() {
        let mut cfg = Config::parse(RULES);
        let mut session = Session::new(&cfg);
        let notepad = Identity { class: Some("Notepad".into()), exe: Some(r"C:\Windows\notepad.exe".into()), title: None };
        picked(&mut cfg, &mut session, notepad);
        let card = session.snapshot(&cfg).picked.expect("a card");
        assert_eq!(card.link, None);
        assert_eq!(card.id.title, None, "an unread field stays unread for the card to leave out");

        session.apply(&mut cfg, &Intent::StartPick);
        session.apply(&mut cfg, &Intent::Picked(None));
        let snap = session.snapshot(&cfg);
        assert_eq!(snap.picked, None);
        assert_eq!(snap.pick_note.as_deref(), Some("Nothing of another program was under the crosshair."));
    }

    #[test]
    fn create_appends_a_named_rule_with_the_conditions_and_the_card_makes_way() {
        let mut cfg = Config::parse(RULES);
        let mut session = Session::new(&cfg);
        picked(&mut cfg, &mut session, firefox());
        let rows = vec![
            (Field::Exe, Op::EndsWith, false, r"\firefox.exe".to_string()),
            (Field::Class, Op::Equals, false, "MozillaWindowClass".to_string()),
        ];
        assert!(session.apply(&mut cfg, &Intent::CreateFromPick(rows.clone())).changed);
        assert_eq!(cfg.rules.len(), 3);
        assert_eq!(cfg.rules[2].name.as_deref(), Some("firefox"), "the program's name");
        let snap = session.snapshot(&cfg);
        assert_eq!(conditions(&snap.rules[2]), rows);
        assert_eq!(snap.picked, None);
        assert!(!snap.picking);
        assert!(snap.dirty > 0);
        // The two rules that were there are as they were.
        assert_eq!(cfg.rules[0].name.as_deref(), Some("browser"));
    }

    #[test]
    fn create_with_nothing_to_write_or_no_card_does_nothing() {
        let mut cfg = Config::parse(RULES);
        let before = cfg.clone();
        let mut session = Session::new(&cfg);
        assert_eq!(session.apply(&mut cfg, &Intent::CreateFromPick(exe_ends())), Effect::default(), "no card open");
        picked(&mut cfg, &mut session, firefox());
        assert_eq!(session.apply(&mut cfg, &Intent::CreateFromPick(Vec::new())), Effect::default());
        assert_eq!(cfg, before);
        assert!(session.snapshot(&cfg).picked.is_some(), "the card stays for another try");
    }

    /// **A pick armed from inside a rule appends to it** (A-1a): no card, one edit.
    #[test]
    fn a_pick_armed_from_a_rule_appends_program_class_and_title_to_it() {
        let mut cfg = Config::parse(RULES);
        let mut session = Session::new(&cfg);
        assert_eq!(session.apply(&mut cfg, &Intent::StartPickInto(1)), Effect { act: Some(Act::Pick), ..Effect::default() });
        assert!(session.snapshot(&cfg).picking);
        assert!(session.apply(&mut cfg, &Intent::Picked(Some(firefox()))).changed);
        let snap = session.snapshot(&cfg);
        assert_eq!(snap.picked, None, "no card");
        assert!(!snap.picking);
        assert_eq!(
            conditions(&snap.rules[1]),
            vec![
                (Field::Title, Op::Contains, false, "Gmail".to_string()),
                (Field::Exe, Op::EndsWith, false, r"\firefox.exe".to_string()),
                (Field::Class, Op::Equals, false, "MozillaWindowClass".to_string()),
                (Field::Title, Op::Contains, false, "微信 — 聊天 - Mozilla Firefox".to_string()),
            ]
        );
        assert_eq!(cfg.rules[1].name.as_deref(), Some("firefox"), "an unnamed rule takes the program's name");
        assert_eq!(cfg.rules.len(), 2);
        assert!(snap.dirty > 0);
        assert_eq!(snap.pick_note, None);
    }

    #[test]
    fn a_pick_into_a_rule_with_a_predicate_property_takes_the_title_too() {
        let mut cfg = Config::parse(RULES);
        let mut session = Session::new(&cfg);
        session.apply(&mut cfg, &Intent::StartPickInto(0));
        assert!(session.apply(&mut cfg, &Intent::Picked(Some(firefox()))).changed);
        let snap = session.snapshot(&cfg);
        assert_eq!(
            conditions(&snap.rules[0]),
            vec![
                (Field::Exe, Op::Equals, false, r"C:\Apps\firefox.exe".to_string()),
                (Field::Exe, Op::EndsWith, false, r"\firefox.exe".to_string()),
                (Field::Class, Op::Equals, false, "MozillaWindowClass".to_string()),
                (Field::Title, Op::Contains, false, "微信 — 聊天 - Mozilla Firefox".to_string()),
            ]
        );
        assert_eq!(snap.pick_note, None);
        assert_eq!(cfg.rules[0].name.as_deref(), Some("browser"), "a name is kept");
    }

    #[test]
    fn a_held_pick_from_a_rule_appends_on_release_and_a_repeat_adds_nothing() {
        let mut cfg = Config::parse(RULES);
        let mut session = Session::new(&cfg);
        assert_eq!(session.apply(&mut cfg, &Intent::HoldPickInto(1)), Effect::default());
        assert_eq!(session.apply(&mut cfg, &Intent::DropPick).act, Some(Act::PickHere));
        assert!(session.apply(&mut cfg, &Intent::Picked(Some(firefox()))).changed);
        assert_eq!(cfg.rules[1].criteria.len(), 4);

        let after = cfg.clone();
        session.apply(&mut cfg, &Intent::StartPickInto(1));
        assert_eq!(session.apply(&mut cfg, &Intent::Picked(Some(firefox()))), Effect::default());
        assert_eq!(cfg, after);
        assert!(session.snapshot(&cfg).pick_note.is_some_and(|n| n.contains("already has")));
    }

    #[test]
    fn a_pick_into_a_rule_that_reads_nothing_or_finds_nothing_writes_nothing() {
        let mut cfg = Config::parse(RULES);
        let before = cfg.clone();
        let mut session = Session::new(&cfg);
        session.apply(&mut cfg, &Intent::StartPickInto(1));
        session.apply(&mut cfg, &Intent::Picked(None));
        assert_eq!(session.snapshot(&cfg).pick_note.as_deref(), Some("Nothing of another program was under the crosshair."));
        session.apply(&mut cfg, &Intent::StartPickInto(1));
        let unread = Identity { class: None, exe: None, title: None };
        assert_eq!(session.apply(&mut cfg, &Intent::Picked(Some(unread))), Effect::default());
        assert!(session.snapshot(&cfg).pick_note.is_some_and(|n| n.contains("Nothing could be read")));
        session.apply(&mut cfg, &Intent::StartPickInto(9));
        assert_eq!(session.apply(&mut cfg, &Intent::Picked(Some(firefox()))), Effect::default());
        assert_eq!(cfg, before);
        assert_eq!(session.snapshot(&cfg).picked, None);
    }

    /// The toolbar's pick still lands as the card, however the last pick was armed.
    #[test]
    fn the_toolbar_pick_after_a_rule_pick_still_shows_the_card() {
        let mut cfg = Config::parse(RULES);
        let before = cfg.clone();
        let mut session = Session::new(&cfg);
        session.apply(&mut cfg, &Intent::StartPickInto(1));
        session.apply(&mut cfg, &Intent::StartPick);
        session.apply(&mut cfg, &Intent::Picked(Some(firefox())));
        assert!(session.snapshot(&cfg).picked.is_some());
        assert_eq!(cfg, before);
        session.apply(&mut cfg, &Intent::CloseReport);
        session.apply(&mut cfg, &Intent::HoldPickInto(1));
        session.apply(&mut cfg, &Intent::CancelPick);
        session.apply(&mut cfg, &Intent::HoldPick);
        session.apply(&mut cfg, &Intent::Picked(Some(firefox())));
        assert!(session.snapshot(&cfg).picked.is_some());
        assert_eq!(cfg, before);
    }

    /// **Press, drag, release** (decision 9, the retired window's gesture): the button held
    /// down is the window's own drag, so the shell puts no crosshair window up; letting go
    /// asks the shell what is under the pointer, and its answer is an ordinary `Picked`.
    #[test]
    fn a_held_pick_needs_no_crosshair_window_and_letting_go_asks_where_it_landed() {
        let mut cfg = Config::parse(RULES);
        let mut session = Session::new(&cfg);
        assert_eq!(session.apply(&mut cfg, &Intent::HoldPick), Effect::default());
        let snap = session.snapshot(&cfg);
        assert!(snap.picking);
        assert_eq!(snap.pick_note.as_deref(), Some("Hold and drag the crosshair onto a window, then let go. Esc cancels."));
        assert_eq!(session.apply(&mut cfg, &Intent::DropPick), Effect { act: Some(Act::PickHere), ..Effect::default() });
        session.apply(&mut cfg, &Intent::Picked(Some(firefox())));
        assert_eq!(session.snapshot(&cfg).picked.map(|r| r.link), Some(Some((0, "browser".into()))));

        // Nothing held, or `Esc` first: letting go means nothing.
        assert_eq!(session.apply(&mut cfg, &Intent::DropPick), Effect::default());
        session.apply(&mut cfg, &Intent::HoldPick);
        assert_eq!(session.apply(&mut cfg, &Intent::CancelPick).act, Some(Act::Disarm));
        assert_eq!(session.apply(&mut cfg, &Intent::DropPick), Effect::default());
        assert!(!session.snapshot(&cfg).picking);
    }

    #[test]
    fn esc_or_leaving_the_window_ends_the_pick_and_a_late_click_is_ignored() {
        for leave in [Intent::CancelPick, Intent::Closed, Intent::Cancel] {
            let mut cfg = Config::parse(RULES);
            let before = cfg.clone();
            let mut session = Session::new(&cfg);
            session.apply(&mut cfg, &Intent::StartPick);
            assert_eq!(session.apply(&mut cfg, &leave).act, Some(Act::Disarm), "{leave:?}");
            assert!(!session.snapshot(&cfg).picking);
            assert_eq!(session.apply(&mut cfg, &Intent::Picked(Some(firefox()))), Effect::default());
            assert_eq!(cfg, before);
        }
        // Nothing armed: leaving asks the shell for nothing.
        let mut cfg = Config::parse(RULES);
        let mut session = Session::new(&cfg);
        assert_eq!(session.apply(&mut cfg, &Intent::Closed).act, None);
    }

    /// **Why a title beside a predicate property is refused** (spec-review follow-up): the file
    /// steps a predicate property over on a title rule, so whatever the tab leaves must read
    /// back from the file as it stands live.
    #[test]
    fn what_the_rules_tab_leaves_reads_back_the_same_from_the_file() {
        use niriwin::model::rule_editor::{rules_toml, RULE_ACTION};
        use niriwin::model::settings::Value;
        let mut cfg = Config::parse(RULES);
        let mut session = Session::new(&cfg);
        picked(&mut cfg, &mut session, firefox());
        for word in ["Tile", "Float", "Exclude"] {
            session.apply(&mut cfg, &Intent::Edit(RULE_ACTION, Value::Ruled { index: 1, inner: Box::new(Value::Text(word.into())) }));
        }
        assert_eq!(Config::parse(&rules_toml(&cfg)).rules, cfg.rules, "the file would say something else after a restart");
        assert_eq!(cfg.rules[0].properties.floating, Some(true), "the Float rule is still Float");
    }
}

#[test]
fn a_followed_wallpaper_is_nobodys_draft_so_a_choice_is_still_saved() {
    use niriwin::model::settings::{palette_from_pixels, Value};
    let mut cfg = Config::default();
    cfg.follow_wallpaper = true;
    let mut session = Session::new(&cfg);
    // A dark picture with an orange part: not the shipped palette.
    let mut picture = vec![0x10_18_30; 800];
    picture.extend([0xF0_80_20; 200]);
    let palette = palette_from_pixels(&picture);
    let effect = session.apply(&mut cfg, &Intent::FollowPalette(palette));
    assert!(effect.changed && !effect.save);
    assert_eq!((cfg.palette, session.snapshot(&cfg).dirty), (palette, 0));
    assert!(session.apply(&mut cfg, &Intent::Keep("frame.skin", Value::Chosen("glass"))).save);
    // Cancel after a draft goes back to the colours being followed, not to those of the start.
    session.apply(&mut cfg, &gap("24"));
    session.apply(&mut cfg, &Intent::Cancel);
    assert_eq!(cfg.palette, palette);
}

#[test]
fn a_choice_made_on_the_shell_is_saved_at_once_but_never_takes_a_draft_with_it() {
    use niriwin::model::skin::Skin;
    let skin = |w| Intent::Keep("frame.skin", Value::Chosen(w));
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    let effect = session.apply(&mut cfg, &skin("glass"));
    assert!(effect.changed && effect.save);
    assert_eq!((cfg.frame.skin, session.snapshot(&cfg).dirty), (Skin::Glass, 0));
    assert!(!session.apply(&mut cfg, &skin("wood")).save, "a refused word saves nothing");
    // With a draft in the window the choice is live and waits for its Save.
    session.apply(&mut cfg, &gap("24"));
    let effect = session.apply(&mut cfg, &skin("amber"));
    assert!(effect.changed && !effect.save);
    assert_eq!((cfg.frame.skin, session.snapshot(&cfg).dirty), (Skin::Amber, 2));
}
