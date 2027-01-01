//! **The configurator seam** (`configurator-port/spec.md`, *The configurator seam*): the one
//! boundary between the settings window and the rest of the program, pure data both ways.
//!
//! * **Inbound, [`Snapshot`]:** what the window shows - the whole [`Config`] plus the
//!   transient state around it. Pushed after every applied intent, load, save and cancel.
//!   Later tickets add fields (conflict note, pick report, locks). A few fields are the
//!   shell's facts (monitors, system accent, autostart, icon font): the session leaves
//!   them empty and the pump fills them in as it publishes.
//! * **Outbound, [`Intent`]:** what the person did. The window decides nothing; the pump
//!   hands each intent to [`Session::apply`] and does what the returned [`Effect`] says.
//!
//! [`Session`] is the model half the pump keeps next to the live config: the config as it
//! stood at the last write (what Cancel puts back), the [`Dirty`] set (what the bottom
//! strip counts), the per-axis preset Revert and the preset a hovered tile is previewing.
//! Nothing here knows about Win32 or Slint.

use crate::model::attrs::Identity;
use crate::model::config::{self, Config, Output, Palette};
use crate::model::rules::{Field, Op};
use crate::model::events::Chord;
use crate::model::input::{self, Conflict};
use crate::model::rule_editor::{self, RulePanel, RuleUndo};
use crate::model::settings::{self, Dirty, Kind, PresetAxis, PresetUndo, Value, BINDINGS_CHORD, CANCEL};

const MASK_VK: &str = "keyboard.mask-vk";
/// A bare `Esc` while recording: "record nothing", as the retired Direct2D window had it.
const VK_ESCAPE: u32 = 0x1B;

fn act(a: Act) -> Effect {
    Effect { act: Some(a), ..Effect::default() }
}

/// **What the window is fed.** A copy, never a handle: the window runs on its own thread
/// and must not reach the pump's value.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub config: Config,
    /// How many keys are touched since the last save.
    pub dirty: usize,
    /// The bottom strip's words for `dirty` - "All edits saved" / "N unsaved edits".
    pub status: String,
    /// **The palette the window wears** - the live one, or the tile being hovered. The
    /// controls read `config`, so a preview never shows up as an edited value.
    pub palette: Palette,
    /// One per axis, in [`PresetAxis::ALL`] order; read it through [`Snapshot::preset`].
    pub presets: [PresetView; 3],
    /// **The monitors connected now** - what a named workspace's monitor list offers. The
    /// session does not know them; the pump fills them in as it publishes.
    pub outputs: Vec<Output>,
    /// Each of `outputs`' logical size (pixels / DPI scale), the same order; the Shell preview's aspect. A monitor
    /// with no entry is drawn as 1920 x 1080.
    pub output_sizes: Vec<(u32, u32)>,
    /// **The open windows** (visible, not cloaked, not ours, one per identity): what a
    /// rule's "Catches N open windows now" reads. The pump fills them in as it publishes.
    pub windows: Vec<Identity>,
    /// **The contrast note** (story 41): zero, one or two lines about the palette the
    /// controls show, computed here, never stored.
    pub contrast: Vec<String>,
    /// "Press a key" is waiting on the hook for the masking key.
    pub mask_armed: bool,
    /// Windows' own accent colour, for the accent's "System" swatch. The shell reads it as
    /// it publishes; `None` when it could not.
    pub system_accent: Option<u32>,
    /// Whether the Startup-folder shortcut exists - the shell looks as it publishes.
    pub autostart: bool,
    /// The icon font chosen at startup - the shell's fact, shown read-only.
    pub icon_font: String,
    /// The system asks for reduced motion (and the program respects it): previews hold still.
    /// The shell reads it as it publishes.
    pub reduced_motion: bool,
    /// The action "Record" is waiting on the hook for (story 50).
    pub recording: Option<String>,
    /// What the last recorded or typed chord meant (story 51).
    pub chord_note: Option<ChordNote>,
    /// **Every rule, as the Rules tab shows it** (stories 52, 56-58): rail row, panel
    /// values, locks with their reasons. File order.
    pub rules: Vec<RulePanel>,
    /// The one-level Undo of a rule delete (story 59): where the rule would go back, and
    /// the line the tab shows, naming the rule by its conditions ("Rule deleted: executable
    /// equals \"firefox.exe\"."). `None` when there is nothing to undo.
    pub rule_undo: Option<(usize, String)>,
    /// The crosshair is up (Pick Window or `from a window`): the next click on any window
    /// answers it, `Esc` takes it down.
    pub picking: bool,
    /// **The picked window's card** (`rules-redesign` R-05), which takes the rule panel's place
    /// until it is acted on, cancelled or a rule is chosen. Recomputed against the live rules
    /// on every snapshot.
    pub picked: Option<PickCard>,
    /// One line about the pick: what to do while the crosshair is up; after it, what has
    /// no card to show it in - nothing under the crosshair, or what a pick into a rule left out.
    pub pick_note: Option<String>,
    /// **The file on disk is broken** (ADR 0008): why it was refused. The program runs on the
    /// last config that read; the window says so until the file reads again.
    pub file_error: Option<String>,
}

/// **What Pick Window found**: the window's identity (three fields, `None` unread) and the
/// first rule that already catches it as a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickCard {
    pub id: Identity,
    /// The first rule that catches the window: its index and its name (or what it catches).
    pub link: Option<(usize, String)>,
}

/// **The Bindings panel's note** about the last chord given to `action`: free, already
/// its own, taken from another action, the shell's, unreachable - or "Nothing recorded".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChordNote {
    pub action: String,
    pub text: String,
    /// The chord costs something: another action lost it, or it is the shell's, or it
    /// never arrives.
    pub warn: bool,
}

impl Snapshot {
    pub fn preset(&self, axis: PresetAxis) -> PresetView {
        self.presets[axis as usize]
    }
}

/// **One preset axis as the window shows it** (stories 30-32).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresetView {
    /// The preset the live config matches on this axis; `None` is "Custom".
    pub current: Option<usize>,
    /// Whether the axis's Revert has something to put back.
    pub revert: bool,
}

/// **What the window answers with.**
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    /// One key's new value, through the one edit door ([`settings::edit`]).
    Edit(&'static str, Value),
    /// One key chosen on the shell itself (a chord, a panel's button), where there is no Save to press:
    /// written to the file at once - unless the window holds unsaved edits, which it then joins.
    Keep(&'static str, Value),
    /// Several keys in one edit (a Shell tile writes two): one effect, so one snapshot and one undo step.
    EditAll(Vec<(&'static str, Value)>),
    /// A preset tile pressed: its axis is written and the old values stashed for Revert.
    ApplyPreset(PresetAxis, usize),
    /// "From wallpaper" pressed: the shell reads the desktop picture and answers with
    /// [`Intent::ApplyPalette`].
    FromWallpaper,
    /// A palette made from the wallpaper ([`settings::palette_from_pixels`]), handed in by
    /// the pump and written like a palette tile, Revert included.
    ApplyPalette(Palette),
    /// The palette of a wallpaper being followed: nobody pressed anything, so it is no draft.
    FollowPalette(Palette),
    /// The pointer is on a tile (`Some`) or on none (`None`). Every axis previews on the
    /// real windows (story 30); nothing is counted.
    PreviewPreset(Option<(PresetAxis, usize)>),
    /// The axis's Revert pressed.
    RevertPreset(PresetAxis),
    /// A colour role's "More...": the system colour picker. Its answer comes back as an
    /// ordinary [`Intent::Edit`] of the role.
    PickColour(&'static str),
    /// The Program card's autostart switch - the Startup folder, never the file.
    SetAutostart(bool),
    OpenLog,
    DumpRefusals,
    /// `keyboard.mask-vk`'s "Press a key": the hook takes the next key.
    StartMaskCapture,
    /// The key the hook took, handed in by the pump.
    MaskCaptured(u32),
    /// The Bindings panel's Record, for this action (`"focus-workspace 3"`): the hook
    /// takes the next chord.
    StartChordRecord(String),
    /// The chord the hook took, handed in by the pump. A typed chord is an ordinary
    /// [`Intent::Edit`] of [`BINDINGS_CHORD`], and means the same.
    ChordRecorded(Chord),
    /// The Rules tab's Add: an empty rule at the end of file order. A rule's own fields
    /// are ordinary [`Intent::Edit`]s of the `rule.*` ids.
    AddRule,
    /// Delete the rule at this index, keeping it for [`Intent::UndoRuleDelete`].
    DeleteRule(usize),
    /// Delete exception `.1` of the rule at `.0`, keeping it for [`Intent::UndoRuleDelete`].
    DeleteException(usize, usize),
    /// Put the last deleted rule back where it stood.
    UndoRuleDelete,
    /// Every rule, as `[[window-rule]]` blocks, onto the clipboard.
    CopyRulesToml,
    /// Pick Window: the crosshair's next click shows the pick card.
    StartPick,
    /// The panel's `from a window`, for the rule at this index: the crosshair's release appends
    /// Program, Class and Title to that rule (A-1a) and shows no card.
    StartPickInto(usize),
    /// [`Intent::StartPickInto`] pressed and held, as [`Intent::HoldPick`] is [`Intent::StartPick`].
    HoldPickInto(usize),
    /// An exception's `from a window` (rule `.0`, exception `.1`): the release appends the
    /// window's class and whole title to that exception, never the program (the parent's).
    StartPickIntoException(usize, usize),
    /// [`Intent::StartPickIntoException`] pressed and held, as [`Intent::HoldPickInto`] is [`Intent::StartPickInto`].
    HoldPickIntoException(usize, usize),
    /// Pick Window **pressed and held**: the retired window's press-drag-release. The window's
    /// own drag carries the crosshair, so the shell puts no crosshair window up;
    /// [`Intent::StartPick`] is the keyboard's door, where no button is held.
    HoldPick,
    /// The held button let go, anywhere on the desktop: the shell reads what is under the
    /// pointer and answers with [`Intent::Picked`].
    DropPick,
    /// What the crosshair's click found, handed in by the pump - `None` when it was no
    /// window of another program.
    Picked(Option<Identity>),
    /// `Esc` while the crosshair is up.
    CancelPick,
    /// The card makes way for the panel: Cancel, `Esc`, or a rule chosen in the rail or by its link.
    CloseReport,
    /// The card's Create: a rule with these conditions is appended, named after the program,
    /// and the card closes. The window chooses the new last rule.
    CreateFromPick(Vec<(Field, Op, bool, String)>),
    /// Write the file, keep the window.
    Apply,
    /// Write the file; the window hides itself.
    SaveAndClose,
    /// Put the last written config back, live; the window hides itself.
    Cancel,
    /// The window was closed (caption, `Esc`). Unsaved edits stay live and counted.
    Closed,
}

/// **What the pump must do after one intent.**
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Effect {
    /// The live config changed: send `Configured` and spread it to the shell.
    pub changed: bool,
    /// Write the live config to the file.
    pub save: bool,
    /// What the windows wear changed without the config changing (a preset preview began
    /// or ended): the running program takes [`Session::shown`] - a density preview re-lays
    /// the real windows - and nothing is counted or saved.
    pub repaint: bool,
    /// Something only the shell can do, asked for by the intent.
    pub act: Option<Act>,
    /// Put "Start with Windows" back to this: Cancel undoing a toggle made in the session.
    /// Apart from `act`, because Cancel may also have a capture to disarm.
    pub autostart: Option<bool>,
}

/// **What the shell must do for an intent** - Win32 acts the model decides on and never
/// performs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Open the system colour picker for this colour role.
    PickColour(&'static str),
    /// Read the desktop wallpaper's pixels; the palette comes back as [`Intent::ApplyPalette`].
    ReadWallpaper,
    /// Create (`true`) or remove the Startup-folder shortcut.
    SetAutostart(bool),
    OpenLog,
    DumpRefusals,
    /// Arm the keyboard hook to take the next key as the masking key.
    CaptureMask,
    /// Arm the keyboard hook to take the next chord for the Bindings panel.
    RecordChord,
    /// Put [`rule_editor::rules_toml`] of the live config on the clipboard.
    CopyRulesToml,
    /// Put the crosshair up; its click comes back as [`Intent::Picked`].
    Pick,
    /// Read the window under the pointer now (a held pick let go); it comes back as
    /// [`Intent::Picked`].
    PickHere,
    /// Leave every open capture without an answer: the crosshair down, the hook's chord
    /// recorder and mask capture disarmed. A capture left armed behind a hidden window
    /// would take the next click or key anywhere (ticket 12).
    Disarm,
}

/// **The configurator's model state**, kept by the pump for the life of the process - so
/// a hidden window loses nothing.
#[derive(Clone, Debug)]
pub struct Session {
    saved: Config,
    dirty: Dirty,
    undo: PresetUndo,
    /// The preset a hovered tile is showing; never written into the config.
    preview: Option<(PresetAxis, usize)>,
    /// The hook is waiting for the masking key.
    mask_armed: bool,
    /// The action the hook's next chord is for.
    recording: Option<String>,
    chord_note: Option<ChordNote>,
    /// The rule Delete last removed, until Save, Cancel or the next rule-shaped act.
    rule_undo: RuleUndo,
    /// The crosshair is up.
    picking: bool,
    /// "Start with Windows" as it was before this session first toggled it; Cancel puts
    /// it back (Settings-Window.md: Cancel goes back to the last saved state).
    autostart_was: Option<bool>,
    /// ...carried by a held button (press, drag, release) rather than the crosshair window.
    held: bool,
    /// ...armed from this rule's panel: its release appends to the rule instead of showing the card.
    into: Option<usize>,
    /// ...and, with `into`, this one of its exceptions: the release appends the class and the title.
    into_exception: Option<usize>,
    /// The window the card is about, until the card makes way.
    report: Option<Identity>,
    pick_note: Option<String>,
    /// Why the file on disk was refused the last time it was read again (ADR 0008).
    file_error: Option<String>,
}

impl Session {
    /// `saved` is what the file said at startup.
    pub fn new(saved: &Config) -> Self {
        Session {
            saved: saved.clone(),
            dirty: Dirty::new(),
            undo: PresetUndo::new(),
            preview: None,
            mask_armed: false,
            recording: None,
            chord_note: None,
            rule_undo: RuleUndo::new(),
            picking: false,
            autostart_was: None,
            held: false,
            into: None,
            into_exception: None,
            report: None,
            pick_note: None,
            file_error: None,
        }
    }

    /// The file on disk was read again and refused (`Some`), or read (`None`).
    pub fn set_file_error(&mut self, e: Option<String>) {
        self.file_error = e;
    }

    pub fn apply(&mut self, cfg: &mut Config, intent: &Intent) -> Effect {
        match intent {
            Intent::Edit(BINDINGS_CHORD, Value::Bound { action, chord }) => match settings::read_bound(chord) {
                Some(chord) if config::parse_action(action).is_some() => {
                    Effect { changed: self.bind(cfg, action, chord), ..Effect::default() }
                }
                _ => Effect::default(),
            },
            Intent::Edit(id, value) => Effect { changed: self.edit(cfg, id, value), ..Effect::default() },
            Intent::Keep(id, value) => {
                let clean = self.dirty.count() == 0;
                let changed = self.edit(cfg, id, value);
                let kept = if clean && changed { self.apply(cfg, &Intent::Apply) } else { Effect::default() };
                Effect { changed, ..kept }
            }
            Intent::EditAll(edits) => {
                let mut changed = false;
                for (id, value) in edits {
                    changed |= self.edit(cfg, id, value);
                }
                Effect { changed, ..Effect::default() }
            }
            Intent::ApplyPreset(axis, index) => {
                let mut next = cfg.clone();
                self.undo.press(*axis, *index, &mut next);
                Effect { changed: self.write_axis(cfg, *axis, &next), ..Effect::default() }
            }
            Intent::FromWallpaper => act(Act::ReadWallpaper),
            // Noted as an edit, it would leave the session a draft and no `Keep` would be saved.
            Intent::FollowPalette(palette) => {
                let changed = std::mem::replace(&mut cfg.palette, *palette) != *palette;
                // Following switched on in the window and not saved yet: Cancel still has the old colours.
                if self.saved.follow_wallpaper {
                    self.saved.palette = *palette;
                }
                Effect { changed, ..Effect::default() }
            }
            Intent::ApplyPalette(palette) => {
                let mut next = cfg.clone();
                self.undo.press_palette(*palette, &mut next);
                Effect { changed: self.write_axis(cfg, PresetAxis::Palette, &next), ..Effect::default() }
            }
            Intent::RevertPreset(axis) => {
                let mut next = cfg.clone();
                let changed = self.undo.revert(*axis, &mut next) && self.write_axis(cfg, *axis, &next);
                Effect { changed, ..Effect::default() }
            }
            // Every axis previews on the real windows (story 30): a palette recolours, a
            // density re-lays, a motion retunes the springs - never an edit.
            Intent::PreviewPreset(hover) => {
                let known = |(axis, i): &(PresetAxis, usize)| *i < settings::preset_names(*axis).len();
                self.set_preview(hover.filter(known))
            }
            Intent::PickColour(role) => match settings::kind_of(role) {
                Some(Kind::Colour) => act(Act::PickColour(role)),
                _ if settings::is_bar_tint(role) => act(Act::PickColour(role)),
                _ => Effect::default(),
            },
            Intent::SetAutostart(on) => {
                self.autostart_was.get_or_insert(!*on);
                act(Act::SetAutostart(*on))
            }
            Intent::OpenLog => act(Act::OpenLog),
            Intent::DumpRefusals => act(Act::DumpRefusals),
            Intent::StartMaskCapture => {
                self.mask_armed = true;
                act(Act::CaptureMask)
            }
            // `Esc` leaves the capture (story 8), and a key arriving with nothing armed - the
            // window closed first - means nothing.
            Intent::MaskCaptured(vk) if *vk == VK_ESCAPE || !self.mask_armed => {
                self.mask_armed = false;
                Effect::default()
            }
            // Any other key is the ordinary edit - the one door, the one count.
            Intent::MaskCaptured(vk) => {
                self.mask_armed = false;
                Effect { changed: self.edit(cfg, MASK_VK, &Value::Text(vk.to_string())), ..Effect::default() }
            }
            Intent::StartChordRecord(action) if config::parse_action(action).is_some() => {
                self.recording = Some(action.clone());
                self.chord_note = None;
                act(Act::RecordChord)
            }
            Intent::StartChordRecord(_) => Effect::default(),
            Intent::ChordRecorded(chord) => match self.recording.take() {
                None => Effect::default(),
                Some(action) if chord.vk == VK_ESCAPE && chord.modifiers == 0 => {
                    self.chord_note = Some(ChordNote { action, text: "Nothing recorded.".into(), warn: false });
                    Effect::default()
                }
                Some(action) => Effect { changed: self.bind(cfg, &action, Some(*chord)), ..Effect::default() },
            },
            // A rule added, deleted or put back counts like any edit: Apply writes the
            // rules file whole, so there must be something for it to write.
            Intent::AddRule => {
                self.rule_undo.clear();
                self.quiet_pick();
                let changed = settings::edit(cfg, rule_editor::RULE_NEW, &Value::Pressed);
                if changed {
                    self.dirty.note(rule_editor::RULE_NEW, &Value::NewRule);
                }
                Effect { changed, ..Effect::default() }
            }
            Intent::DeleteRule(at) => match self.rule_undo.delete(cfg, *at) {
                Some(value) => {
                    self.quiet_pick();
                    self.dirty.note(rule_editor::RULE_DELETE, &value);
                    Effect { changed: true, ..Effect::default() }
                }
                None => Effect::default(),
            },
            Intent::DeleteException(at, exception) => match self.rule_undo.delete_exception(cfg, *at, *exception) {
                Some(value) => {
                    self.quiet_pick();
                    self.dirty.note(rule_editor::RULE_DELETE, &value);
                    Effect { changed: true, ..Effect::default() }
                }
                None => Effect::default(),
            },
            Intent::UndoRuleDelete => match self.rule_undo.undo(cfg) {
                Some((_, value)) => {
                    self.quiet_pick();
                    self.dirty.note(rule_editor::RULE_UNDO, &value);
                    Effect { changed: true, ..Effect::default() }
                }
                None => Effect::default(),
            },
            Intent::CopyRulesToml => act(Act::CopyRulesToml),
            Intent::StartPick => self.arm(false, None, None),
            Intent::StartPickInto(at) => self.arm(false, Some(*at), None),
            Intent::StartPickIntoException(at, exception) => self.arm(false, Some(*at), Some(*exception)),
            // Held: the window's own drag is the crosshair, so the shell has nothing to put up.
            Intent::HoldPick => Effect { act: None, ..self.arm(true, None, None) },
            Intent::HoldPickInto(at) => Effect { act: None, ..self.arm(true, Some(*at), None) },
            Intent::HoldPickIntoException(at, exception) => Effect { act: None, ..self.arm(true, Some(*at), Some(*exception)) },
            Intent::DropPick if self.picking && self.held => act(Act::PickHere),
            Intent::DropPick => Effect::default(),
            // A click after `Esc` or a close finds nothing armed and means nothing.
            Intent::Picked(found) => match (std::mem::take(&mut self.picking), found) {
                (false, _) => Effect::default(),
                (true, None) => {
                    self.pick_note = Some("Nothing of another program was under the crosshair.".into());
                    Effect::default()
                }
                (true, Some(id)) => match self.into.take() {
                    Some(at) => match self.into_exception.take() {
                        Some(exception) => self.append_to_exception(cfg, at, exception, id.clone()),
                        None => self.append_pick(cfg, at, id.clone()),
                    },
                    None => {
                        self.report = Some(id.clone());
                        Effect::default()
                    }
                },
            },
            Intent::CreateFromPick(rows) => self.create_from_pick(cfg, rows),
            Intent::CancelPick => self.disarm(),
            Intent::CloseReport => {
                self.quiet_pick();
                Effect::default()
            }
            // Only the two that write go through here with something to write; a clean
            // session has nothing to save (the buttons are disabled then anyway).
            Intent::Apply | Intent::SaveAndClose if self.dirty.count() > 0 => {
                self.autostart_was = None;
                self.saved = cfg.clone();
                self.dirty.clear();
                // A Revert "lives until the next press on the same axis or until Save";
                // a rule's Undo until Save too.
                self.undo.clear();
                self.rule_undo.clear();
                Effect { save: true, ..self.leave(intent) }
            }
            Intent::Apply | Intent::SaveAndClose => {
                self.autostart_was = None;
                self.leave(intent)
            }
            Intent::Closed => self.leave(intent),
            // Through the same door as every edit, so the model hears it one way only.
            Intent::Cancel => {
                let changed =
                    settings::edit(cfg, CANCEL, &Value::Whole(Box::new(self.saved.clone())));
                self.dirty.clear();
                self.undo.clear();
                self.rule_undo.clear();
                self.chord_note = None;
                Effect { changed, autostart: self.autostart_was.take(), ..self.leave(intent) }
            }
        }
    }

    pub fn snapshot(&self, cfg: &Config) -> Snapshot {
        Snapshot {
            config: cfg.clone(),
            dirty: self.dirty.count(),
            status: self.dirty.summary(),
            palette: self.shown(cfg).palette,
            presets: PresetAxis::ALL.map(|axis| PresetView {
                current: settings::detect_preset(axis, cfg),
                revert: self.undo.available(axis),
            }),
            outputs: Vec::new(),
            output_sizes: Vec::new(),
            windows: Vec::new(),
            contrast: settings::contrast_lines(&cfg.palette),
            mask_armed: self.mask_armed,
            system_accent: None,
            autostart: false,
            icon_font: String::new(),
            reduced_motion: false,
            recording: self.recording.clone(),
            chord_note: self.chord_note.clone(),
            rules: rule_editor::rule_panels(cfg),
            // By its conditions, as the retired window worded it (decision 9).
            rule_undo: self
                .rule_undo
                .at()
                .zip(self.rule_undo.stashed())
                .map(|(at, rule)| {
                    let what = if self.rule_undo.is_exception() { "Exception" } else { "Rule" };
                    (at, format!("{what} deleted: {}.", rule.describe()))
                }),
            picking: self.picking,
            picked: self.report.as_ref().map(|id| PickCard {
                id: id.clone(),
                link: rule_editor::caught_rule(cfg, id).map(|at| {
                    let rule = &cfg.rules[at];
                    (at, rule.name.clone().unwrap_or_else(|| rule.describe()))
                }),
            }),
            // Held: the retired window's words; from the keyboard: the next click.
            pick_note: match (self.picking, self.held) {
                (true, true) => Some("Hold and drag the crosshair onto a window, then let go. Esc cancels.".into()),
                (true, false) => Some("Click any window to pick what should recognise it. Esc cancels.".into()),
                (false, _) => self.pick_note.clone(),
            },
            file_error: self.file_error.clone(),
        }
    }

    /// The crosshair goes up - `held` when a pressed button carries it, `into` the rule whose
    /// panel armed it; whatever the last pick left on screen goes.
    fn arm(&mut self, held: bool, into: Option<usize>, exception: Option<usize>) -> Effect {
        self.quiet_pick();
        self.picking = true;
        self.held = held;
        self.into = into;
        self.into_exception = exception;
        act(Act::Pick)
    }

    /// Every open capture ends unanswered - the crosshair, the chord recorder, the mask
    /// capture - and the shell is asked to disarm only when one was open.
    fn disarm(&mut self) -> Effect {
        self.into = None;
        self.into_exception = None;
        let armed = std::mem::take(&mut self.picking) | std::mem::take(&mut self.mask_armed) | self.recording.take().is_some();
        if armed {
            act(Act::Disarm)
        } else {
            Effect::default()
        }
    }

    /// The card and the pick's note make way for the panel.
    fn quiet_pick(&mut self) {
        self.report = None;
        self.pick_note = None;
    }

    /// **The card's Create** (`rules-redesign` R-05): a new rule is appended, named after the
    /// program, and `rows` are written into it through the one edit door.
    fn create_from_pick(&mut self, cfg: &mut Config, rows: &[(Field, Op, bool, String)]) -> Effect {
        let Some(id) = self.report.clone() else {
            return Effect::default();
        };
        if rows.iter().all(|(.., needle)| needle.trim().is_empty()) {
            return Effect::default();
        }
        self.rule_undo.clear();
        let mut changed = settings::edit(cfg, rule_editor::RULE_NEW, &Value::Pressed);
        self.dirty.note(rule_editor::RULE_NEW, &Value::NewRule);
        let at = cfg.rules.len() - 1;
        let ruled = |inner| Value::Ruled { index: at, inner: Box::new(inner) };
        changed |= self.edit(cfg, rule_editor::RULE_CONDITIONS, &ruled(Value::Conditions(rows.to_vec())));
        if let Some(name) = rule_editor::captured_name(&id) {
            changed |= self.edit(cfg, rule_editor::RULE_NAME, &ruled(Value::Text(name)));
        }
        Effect { changed, ..Effect::default() }
    }

    /// **A pick released over a window, armed from rule `at`'s panel** (A-1a): Program, Class and
    /// Title are appended to its conditions in one edit - no card. Rows the rule has, and fields the
    /// window did not give, add nothing; a rule without a name takes the program's.
    fn append_pick(&mut self, cfg: &mut Config, at: usize, id: Identity) -> Effect {
        let Some(rule) = cfg.rules.get(at) else {
            return Effect::default();
        };
        let rows = rule_editor::appended_conditions(&rule.criteria, &id, true);
        if rows.is_empty() {
            let readable = !rule_editor::appended_conditions(&[], &id, true).is_empty();
            self.pick_note = Some(match readable {
                true => "The rule already has those conditions.".into(),
                false => "Nothing could be read from that window.".into(),
            });
            return Effect::default();
        }
        let mut items: Vec<_> = rule.criteria.iter().map(|c| (c.field(), c.op(), c.negated(), c.raw().to_string())).collect();
        items.extend(rows);
        let name = rule.name.is_none().then(|| rule_editor::captured_name(&id)).flatten();
        let ruled = |inner| Value::Ruled { index: at, inner: Box::new(inner) };
        let mut changed = self.edit(cfg, rule_editor::RULE_CONDITIONS, &ruled(Value::Conditions(items)));
        if let Some(name) = name {
            changed |= self.edit(cfg, rule_editor::RULE_NAME, &ruled(Value::Text(name)));
        }
        Effect { changed, ..Effect::default() }
    }

    /// **A pick released over a window, armed from an exception's sub-card**: the window's
    /// class and whole title are appended, minus what the parent already asks for - the program is
    /// the parent's.
    fn append_to_exception(&mut self, cfg: &mut Config, at: usize, exception: usize, id: Identity) -> Effect {
        let Some((parent, rule)) = cfg.rules.get(at).and_then(|r| Some((r, r.exceptions.get(exception)?))) else {
            return Effect::default();
        };
        let has = [parent.criteria.as_slice(), rule.criteria.as_slice()].concat();
        let rows: Vec<_> = rule_editor::appended_conditions(&has, &id, true).into_iter().filter(|(f, ..)| *f != Field::Exe).collect();
        if rows.is_empty() {
            self.pick_note = Some(match id.class.is_some() || id.title.is_some() {
                true => "The exception or its rule already has that class and title.".into(),
                false => "Nothing could be read from that window.".into(),
            });
            return Effect::default();
        }
        let mut items: Vec<_> = rule.criteria.iter().map(|c| (c.field(), c.op(), c.negated(), c.raw().to_string())).collect();
        items.extend(rows);
        let value = Value::Ruled { index: at, inner: Box::new(Value::Ruled { index: exception, inner: Box::new(Value::Conditions(items)) }) };
        Effect { changed: self.edit(cfg, rule_editor::RULE_CONDITIONS, &value), ..Effect::default() }
    }

    /// **What the surfaces wear**: the live config, with a previewed preset over it.
    pub fn shown(&self, cfg: &Config) -> Config {
        let mut shown = cfg.clone();
        if let Some((axis, i)) = self.preview {
            settings::apply_preset(axis, i, &mut shown);
        }
        shown
    }

    fn edit(&mut self, cfg: &mut Config, id: &'static str, value: &Value) -> bool {
        // A delete's Undo "lives until the next action" on a rule.
        if id.starts_with("rule.") {
            self.rule_undo.clear();
            self.quiet_pick();
        }
        let changed = settings::edit(cfg, id, value);
        // A refused value touched nothing, so it counts nothing.
        if changed {
            self.dirty.note(id, value);
        }
        changed
    }

    /// **`action` gets `chord`** (or none), recorded or typed alike: the note says what the
    /// chord was before the press, and an action that had it is written `none` - the press
    /// takes the chord over (ticket 44), and the file must say so whatever order it lists
    /// the two actions in.
    fn bind(&mut self, cfg: &mut Config, action: &str, chord: Option<Chord>) -> bool {
        let spell = |a: &str, c: Option<Chord>| Value::Bound {
            action: a.to_string(),
            chord: c.map_or_else(|| "none".to_string(), config::spell_chord),
        };
        let table = settings::effective_bindings(cfg);
        let (text, warn) = match chord {
            None => (format!("{action} has no chord now."), false),
            Some(c) => {
                let conflict = input::conflict(&table, c);
                let own = matches!(conflict, Some(Conflict::Bound(had)) if settings::spell_action(had) == action);
                (settings::conflict_note(&table, c, action), conflict.is_some() && !own)
            }
        };
        let displaced = chord.and_then(|c| table.action(c)).map(settings::spell_action).filter(|had| had != action);
        let mut changed = false;
        if let Some(had) = displaced {
            changed |= self.edit(cfg, BINDINGS_CHORD, &spell(&had, None));
        }
        changed |= self.edit(cfg, BINDINGS_CHORD, &spell(action, chord));
        // Said even when nothing changed: "Alt+W is what toggle-tabbed-mode already had."
        self.chord_note = Some(ChordNote { action: action.to_string(), text, warn });
        changed
    }

    /// `next`'s values for every key `axis` owns, written through the one edit door - a
    /// preset is "an edit no different from typing" and counts as the keys it touched.
    fn write_axis(&mut self, cfg: &mut Config, axis: PresetAxis, next: &Config) -> bool {
        let mut changed = false;
        for (id, value) in settings::preset_edits(axis, next) {
            changed |= self.edit(cfg, id, &value);
        }
        changed
    }

    fn set_preview(&mut self, preview: Option<(PresetAxis, usize)>) -> Effect {
        let repaint = self.preview != preview;
        self.preview = preview;
        Effect { repaint, ..Effect::default() }
    }

    /// Apply keeps the window; the three ways out hide it, and a tile hovered the instant
    /// it hides must not leave every surface painted in a preview nobody can leave.
    fn leave(&mut self, intent: &Intent) -> Effect {
        match intent {
            Intent::Apply => Effect::default(),
            // A crosshair or a hook left armed behind a hidden window would take the next
            // click or key anywhere.
            _ => Effect { act: self.disarm().act, ..self.set_preview(None) },
        }
    }
}
