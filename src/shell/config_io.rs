//! Reading the config. **The whole of the I/O and none of the meaning**: the grammar,
//! the defaults and every "that key means nothing here" verdict live in
//! [`crate::model::config`], and this file only opens `.\data\niriwin.toml` and, since
//! ticket `look/33`, `.\data\rules.toml` beside it, hands the text over, and applies the
//! answer.
//!
//! Three things carry the pair:
//!
//! * **Nothing is ever written on the program's own schedule.** A missing config file
//!   means defaults and says so in the log; it does not mean "write a sample one". The
//!   program's promise is that deleting `.\data\` removes every trace.
//!
//!   Ticket 42 narrows that promise rather than dropping it: [`save`] writes, and it is
//!   reached from exactly one place - a button the user pressed in the configurator.
//!   There is no timer, no exit hook and no "your settings have changed, shall I". What
//!   `save` writes to `niriwin.toml` is produced by [`settings::save`], surgically,
//!   one key at a time, through the same TOML document model the read uses, so the
//!   comments and the key order the user wrote survive an edit - a file that does not
//!   parse as TOML is not rewritten at all, because writing must never destroy text that
//!   was never read. `rules.toml` cannot take that same surgical patch - `[[window-rule]]`
//!   is an array of tables with no per-entry key to grip - so `save_rules` writes it
//!   *whole*, from [`rule_editor::rules_toml`], the same pure function Copy as TOML
//!   already used; it keeps the same "never rewrite what it cannot read" refusal, just
//!   aimed at the whole file rather than one key.
//! * **The file is read exactly once, at startup, before the hooks.** The keyboard hook
//!   is handed a *copy* of the chord table (issue 02), so the overrides have to be in it
//!   before that copy is taken. There is still no hot reloading and no second read;
//!   what happens twice is the *applying* - [`spread`] runs again on every live edit
//!   from the configurator, with a value that came from a person rather than from disk
//!   (ticket 41).
//! * **`open-on-output` is honoured here and nowhere else.** Monitors are enumerated
//!   once, the named workspaces are placed once, and no later topology change comes
//!   back through this door - a workspace the user moved, or one that migrated with an
//!   unplugged monitor, must not snap back to what the file said at boot.

use std::path::Path;

use crate::model::config::{self, Config, Output};
use crate::model::intents::Diagnostic;
use crate::model::layout::Layout;
use crate::model::rule_editor;
use crate::model::settings;
use crate::shell::{
    bar, clipboard, log, monitors, motion, mouse, overlay, overview_ui, tab_strip, tray,
};

/// "Reload config" was asked for (the actions panel); the pump answers on its next turn.
static RELOAD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn request_reload() {
    RELOAD.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Whether a reload was asked for since the last call.
pub fn reload_requested() -> bool {
    RELOAD.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// **The file read again, live** (ADR 0008): an edit on disk, or "Reload config". A file
/// that is not TOML is refused whole and the error comes back; the program keeps running on
/// the last config that was - nothing is half-applied. Rules come from `rules.toml` when it
/// exists, exactly as at startup.
pub fn read_again(dir: &Path, log: &mut log::Log) -> Result<Config, String> {
    let path = dir.join(config::FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{} could not be read: {e}", path.display()))?;
    if let Some(e) = config::parse_error(&text) {
        crate::shell::frame::notifs::push("NiriWin".into(), "The config was not reloaded".into(), e.clone());
        return Err(e);
    }
    let mut cfg = Config::parse(&text);
    if let Ok(rules) = std::fs::read_to_string(dir.join(config::RULES_FILE)) {
        if config::parses(&rules) {
            cfg.rules = Config::parse(&rules).rules;
        }
    }
    for d in &cfg.diagnostics {
        report(d, log);
    }
    Ok(cfg)
}

/// When the file was last written, for the rescan's one stat.
pub fn stamp(dir: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(dir.join(config::FILE)).and_then(|m| m.modified()).ok()
}

/// Read the file, apply everything it says, and write every verdict to the log.
///
/// Returns the parsed value, because from ticket 41 there is a **second** application of
/// the same value: the pump keeps it, the configurator edits it, and every edit goes back
/// through [`spread`] and through the seam's own `Configured` event. One value, two
/// occasions, no second vocabulary.
pub fn apply(layout: &mut Layout, dir: &Path, log: &mut log::Log) -> Config {
    let path = dir.join(config::FILE);
    let mut cfg = match std::fs::read_to_string(&path) {
        Ok(text) => {
            log.line(&format!("config: {}", path.display()));
            Config::parse(&text)
        }
        Err(e) => {
            log.line(&format!(
                "config: no {} ({e}); defaults in use",
                path.display()
            ));
            Config::default()
        }
    };

    // **Rules take their own document once one exists** (ticket `look/33`): the GUI's
    // Save writes every rule it holds to `rules.toml` in one pass (`save_rules`, below),
    // the same escape `rules_toml` already gave Copy as TOML - so unlike `FILE`, this
    // document is safe to overwrite whole. Its presence, not a flag, is what says the
    // migration already happened: before the first GUI save there is no such file, and
    // `[[window-rule]]` in `FILE` itself is still every rule there is. A corrupt
    // `rules.toml` is the one case that falls back to `FILE`'s own rules instead of
    // reading nothing - the same "tolerant of what a human might have broken" policy
    // `FILE` already applies to itself.
    let rules_path = dir.join(config::RULES_FILE);
    match std::fs::read_to_string(&rules_path) {
        Ok(text) if config::parses(&text) => {
            cfg.rules = Config::parse(&text).rules;
            log.line(&format!(
                "config: {} ({} window rule(s))",
                rules_path.display(),
                cfg.rules.len()
            ));
        }
        Ok(_) => log.line(&format!(
            "config: {} is not valid TOML; {}'s own window-rule section still in use",
            rules_path.display(),
            config::FILE
        )),
        Err(_) => {} // no rules.toml yet: FILE's own [[window-rule]] section, if any, stands.
    }

    // The monitors, by device name, ahead of `configure`: `open-on-output` on a
    // `[[window-rule]]` resolves against this same list (`niriwin-rules/01`), and
    // `configure` is where the layout takes it, wholesale, exactly as it takes
    // `columns` and the rule set beside it.
    let outputs: Vec<Output> = monitors::enumerate()
        .into_iter()
        .map(|m| Output {
            name: m.device,
            id: m.id,
            primary: m.primary,
            key: m.key,
            label: m.label,
        })
        .collect();

    // Everything the file says about the model, in one call. What comes back is the
    // half of the read policy only the chord table can judge: an action name this
    // version has no verb for.
    let unknown = layout.configure(&cfg, &outputs);
    for d in cfg.diagnostics.iter().chain(unknown.iter()) {
        report(d, log);
    }
    log.line(&format!(
        "config: {} binding override(s), mouse mod bit {}, native-resize {}, default width {:?}, \
         {} window rule(s)",
        cfg.binds.len(),
        cfg.mouse_mod,
        cfg.native_resize,
        cfg.default_width,
        cfg.rules.len()
    ));

    // Everything the same value says to the **shell**, in one call.
    spread(&cfg);

    // Named workspaces were dealt out by `configure` above - the same call that re-deals
    // them on every Apply that changes the records - and its diagnostics were reported
    // with the rest. Only where each one landed is logged here.
    for (monitor, idx, name) in config::place_workspaces(&cfg.workspaces, &outputs).0 {
        log.line(&format!(
            "config: workspace \"{name}\" on {monitor} at {idx}"
        ));
    }
    cfg
}

/// **Everything one config value says to the shell**, in one call - the half of it that
/// never crosses the seam because the model does not branch on any of it: the mouse's
/// `Mod` role, the five colour roles wherever they are worn, the three movements' knobs,
/// and the bar's reservation.
///
/// Called twice and by two occasions, with the same value both times (ticket 41): once
/// from [`apply`] at startup, and again from the pump on every live edit. Extracted rather
/// than duplicated for exactly that reason - a consumer added here and forgotten there is
/// a knob that works from the file and not from the configurator, which is the failure the
/// whole ticket is about.
///
/// Each of the setters below is idempotent and each decides for itself whether anything
/// moved, so calling this on every keystroke costs a handful of atomic compares.
pub fn spread(cfg: &Config) {
    // The mouse `Mod` role. A bit outside the four means the mouse layer takes nothing
    // at all, and the swallow rule follows whatever is set here (ticket 28).
    mouse::set_mod(cfg.mouse_mod);

    // The accent, and at startup the whole of what colour costs: the renderer thread is
    // already up but has created no overlay window yet, so this lands before the class
    // brush the ring, the insertion seam and overview's landing marker are painted with is
    // ever made (ticket 25). Live, those brushes exist, and the setter writes every one of
    // them - the one hook the palette costs.
    let desk = cfg.desk_palette();
    overlay::set_accent(desk.accent);
    overlay::set_floating_ring(cfg.floating_ring);
    overlay::set_sticky_ring(cfg.sticky_ring);
    // The three movements' knobs, which reach the springs and nothing else: the model
    // does not branch on `enabled`, so they never cross the seam (ticket 36).
    motion::set_animations(&cfg.animations);
    // The tab strip wears three of the five now: the backdrop it is drawn on, the
    // accent under the active tab, and the plank's own hairline (ticket look/21).
    tab_strip::set_colors(&desk);
    // Overview wears three more of the five - its backdrop, its labels and its two
    // hairlines - and, until ticket arch-5, wore compiled-in colours instead, which made
    // it the one surface a palette edit left in the old theme.
    overview_ui::set_colors(&desk);
    clipboard::set_enabled(cfg.shelf.clipboard_history);
    crate::shell::rustauncher::set_wanted(cfg.shelf.clipboard_history, cfg.shelf.clipboard_size);

    // The top bar's switch, its height and the roles it paints with. At startup it lands
    // before the first topology, so the first application-bar registration is already the
    // size the user asked for and the model's first work area is already the reduced one
    // (ticket 28); live, a changed height re-docks and the shell publishes the new work
    // area itself.
    bar::configure(cfg);
    // The other edges' application bars, from the same layout.
    crate::shell::appbars::configure(cfg);
    // The shell's kind and the Frame shell's settings: start, restyle or stop the frame.
    crate::shell::frame::configure(cfg);
    // The tray host and the taskbar rule for the other layouts.
    crate::shell::taskbar::follow(cfg);
    crate::shell::brightness::configure(&cfg.frame);
    crate::shell::automation::configure(&cfg.frame.rules);
    crate::shell::bar_panel::configure_tiles(cfg.frame.tiles.clone());
}

/// **The one act that writes the file**, and the whole of the I/O around it: read the
/// text that is there now, hand it and the live value to the pure writer, put back what
/// comes out. Reached only from the configurator's Save button.
///
/// The text is read here and **not** parsed back into a `Config`: `04` killed re-reading,
/// and what is being stored is already the value the program is running on. Reading is how
/// the user's comments, key order and formatting get in front of the writer at all - it is
/// the *text* that is preserved, not the meaning, and the meaning is already live.
///
/// A missing file reads as empty text, which is valid TOML, so the first save writes the
/// keys that differ from the shipped defaults and nothing else. Saving is the one moment
/// the program may create this file, because it is the one moment a person asked it to.
pub fn save(cfg: &Config, dir: &Path, log: &mut log::Log) {
    // **Two documents, one press, and neither may swallow the other.** The rules half
    // goes first because every way this function can stop early is a verdict about
    // `FILE` alone - it is unreadable, or it already says everything - and a rule the
    // user just wrote must survive both of them.
    save_rules(cfg, dir, log);

    let path = dir.join(config::FILE);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let Some(out) = settings::save(cfg, &text) else {
        // The only refusal there is, and it is loud rather than silent: the file holds
        // text this program could not read, so it holds text this program must not touch.
        log.line(&format!(
            "config: {} is not valid TOML; not written",
            path.display()
        ));
        return;
    };
    if out == text {
        return log.line("config: nothing to save");
    }
    match std::fs::write(&path, &out) {
        Ok(()) => log.line(&format!("config: saved {}", path.display())),
        Err(e) => {
            crate::shell::frame::notifs::push("NiriWin".into(), "The config could not be saved".into(), format!("{} ({e})", path.display()));
            log.line(&format!("config: could not write {} ({e})", path.display()))
        }
    }
}

/// **The rules half of [`save`], written whole rather than surgically** (ticket
/// `look/33`): `[[window-rule]]` is an array of tables with nothing in it for a
/// key-by-key patch to grip, the same fact that keeps [`save`] itself from ever
/// touching that section of `FILE`. `rules_toml` already had to solve "every rule, as
/// valid TOML" for Copy as TOML - this is that same pure function, aimed at a file
/// instead of the clipboard.
///
/// Refuses to write over a `rules.toml` a human broke by hand, on the same grounds
/// [`save`] refuses to write over a broken `FILE`: a document this program cannot read
/// is a document it must not overwrite. Writes nothing when there is nothing to say -
/// no rules and no file yet - so an install that never opens the Rules tab never grows
/// one.
fn save_rules(cfg: &Config, dir: &Path, log: &mut log::Log) {
    let path = dir.join(config::RULES_FILE);
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    if !existing.is_empty() && !config::parses(&existing) {
        return log.line(&format!(
            "rules: {} is not valid TOML; not written",
            path.display()
        ));
    }
    if cfg.rules.is_empty() && !path.exists() {
        return;
    }
    let text = rule_editor::rules_toml(cfg);
    if text == existing {
        return;
    }
    match std::fs::write(&path, &text) {
        Ok(()) => log.line(&format!("rules: saved {}", path.display())),
        Err(e) => log.line(&format!("rules: could not write {} ({e})", path.display())),
    }
}

/// One diagnostic, in **both** audiences. The wording lives in [`log::diagnostic_line`]
/// and not here: the config's verdicts and the seam's carry the same eleven consumers,
/// and one of the two writing its own sentences is how the "first word is the key" law
/// rots. The second audience is sorted the same way for the same reason - by
/// [`crate::shell::tray::announce`], which every diagnostic in the program passes through
/// (ticket 39).
///
/// This is where a misconfiguration is announced in practice: the file is read once, at
/// startup, and `04` killed re-reading, so a key this version has no word for happens
/// here or nowhere. The balloon is a pointer at the log rather than a report of it, and
/// there is exactly one per session however many lines went past.
///
/// No window is ever named by a diagnostic born here, so the identity string is empty.
fn report(d: &Diagnostic, log: &mut log::Log) {
    log.line(&log::diagnostic_line(d, ""));
    tray::announce(d, log);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::rules::{Criterion, Field, Op, Properties, Rule};
    use std::sync::atomic::{AtomicU32, Ordering};

    static SEQ: AtomicU32 = AtomicU32::new(0);

    /// A fresh, empty directory under the OS temp dir - `save_rules` and the rules-half
    /// of `apply` are the only things in this module that touch a real filesystem, so
    /// this is the whole of what a test needs instead of the live `.\data\`.
    fn scratch_dir() -> std::path::PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("niriwin-config-io-test-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn one_rule() -> Rule {
        let mut properties = Properties::default();
        properties.exclude = true;
        Rule {
            criteria: vec![Criterion::new(Field::Exe, Op::Equals, false, "chrome.exe")],
            properties,
            name: Some("Chrome".to_string()),
            ..Rule::default()
        }
    }

    /// No rules and no file yet: opening the Rules tab and never touching it must not
    /// grow a `rules.toml` nobody asked for (the same promise `FILE` itself keeps).
    #[test]
    fn nothing_to_save_writes_nothing() {
        let dir = scratch_dir();
        let mut log = log::Log::open(&dir, "test");
        save_rules(&Config::default(), &dir, &mut log);
        assert!(!dir.join(config::RULES_FILE).exists());
    }

    /// The save half: a rule in the live config lands in `rules.toml` as a
    /// `[[window-rule]]` block.
    #[test]
    fn a_rule_is_written_whole() {
        let dir = scratch_dir();
        let mut log = log::Log::open(&dir, "test");
        let mut cfg = Config::default();
        cfg.rules.push(one_rule());
        save_rules(&cfg, &dir, &mut log);
        let text = std::fs::read_to_string(dir.join(config::RULES_FILE)).unwrap();
        assert!(text.contains("[[window-rule]]"), "{text}");
        assert!(text.contains("chrome.exe"), "{text}");
    }

    /// The load half, round-tripped through the same file `a_rule_is_written_whole` just
    /// wrote: `apply`'s own rules-loading fragment, exercised directly since `apply`
    /// itself needs a live `Layout` and real monitors to run end to end.
    #[test]
    fn a_saved_rule_reads_back() {
        let dir = scratch_dir();
        let mut log = log::Log::open(&dir, "test");
        let mut cfg = Config::default();
        cfg.rules.push(one_rule());
        save_rules(&cfg, &dir, &mut log);

        let text = std::fs::read_to_string(dir.join(config::RULES_FILE)).unwrap();
        let reloaded = Config::parse(&text).rules;
        assert_eq!(reloaded, cfg.rules);
    }

    /// **The refusal**: a `rules.toml` a human broke by hand is never overwritten, the
    /// same law [`save`] already keeps for `FILE`. Losing the rule that would have been
    /// written is the acceptable cost - losing the text that was already there is not.
    #[test]
    fn a_broken_rules_file_is_never_overwritten() {
        let dir = scratch_dir();
        let mut log = log::Log::open(&dir, "test");
        std::fs::write(dir.join(config::RULES_FILE), "this is not [ toml").unwrap();
        let mut cfg = Config::default();
        cfg.rules.push(one_rule());
        save_rules(&cfg, &dir, &mut log);
        let text = std::fs::read_to_string(dir.join(config::RULES_FILE)).unwrap();
        assert_eq!(text, "this is not [ toml");
    }

    /// A rule written through the GUI and nothing else touched: `FILE` has nothing new
    /// to say, and that verdict must not carry the rules half away with it.
    #[test]
    fn rules_are_saved_when_the_config_file_has_nothing_new() {
        let dir = scratch_dir();
        let mut log = log::Log::open(&dir, "test");
        let mut cfg = Config::default();
        cfg.rules.push(one_rule());

        save(&cfg, &dir, &mut log);

        let text = std::fs::read_to_string(dir.join(config::RULES_FILE)).unwrap();
        assert!(text.contains("[[window-rule]]"), "{text}");
    }

    /// Deleting the last rule through the GUI and pressing Save must clear the file, not
    /// leave a stale rule behind - `save_rules` has to write even when the new content is
    /// "no rules at all", as long as the file already exists.
    #[test]
    fn deleting_the_last_rule_empties_the_file() {
        let dir = scratch_dir();
        let mut log = log::Log::open(&dir, "test");
        let mut cfg = Config::default();
        cfg.rules.push(one_rule());
        save_rules(&cfg, &dir, &mut log);

        cfg.rules.clear();
        save_rules(&cfg, &dir, &mut log);
        let text = std::fs::read_to_string(dir.join(config::RULES_FILE)).unwrap();
        assert!(!text.contains("[[window-rule]]"), "{text}");
    }
}
