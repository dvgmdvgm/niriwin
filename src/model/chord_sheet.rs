//! **The chord sheet**, the pure half (`.scratch/hotkey-overlay/spec.md`): which chords a
//! held modifier set leads to, and the hold-for-a-moment machine that decides when to show
//! them. No Win32: the hook reports the held set, the shell owns the one [`Machine`] and
//! the window, and the clock is an argument, as it is for the other deadlines.

use crate::model::actions::{self, Action};
use crate::model::config::spell_chord;
use crate::model::events::Chord;
use crate::model::input::{Bindings, VK_A, VK_LMENU, VK_LWIN, VK_MENU, VK_RMENU, VK_RWIN};

/// How long a set with rows must be held before the sheet appears. Fixed, no setting.
pub const DELAY_MS: u64 = 400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The key as the config spells it, without modifiers; a digit group is `1…0`.
    pub key: String,
    /// The verb's config name; an indexed verb's group is `focus-workspace N`.
    pub verb: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    /// The held set, spelled the config's way (`Win+Shift`).
    pub title: String,
    pub rows: Vec<Row>,
}

/// **The sheet for a held set**, read off the live table: rows whose modifiers equal `held`
/// exactly, in action-list order, each indexed verb's keys collapsed into one row. `None`
/// when there is nothing under the set.
pub fn sheet(bindings: &Bindings, held: u32) -> Option<Sheet> {
    // (position in the action list, verb, its chords' vks)
    let mut groups: Vec<(usize, Action, Vec<u32>)> = Vec::new();
    for (c, a) in bindings.rows().filter(|(c, _)| c.modifiers == held) {
        let at = actions::ALL.iter().position(|x| x.as_str() == a.as_str()).unwrap_or(usize::MAX);
        match groups.iter_mut().find(|g| g.0 == at && (a.arity() > 0 || g.1 == a)) {
            Some(g) => g.2.push(c.vk),
            None => groups.push((at, a, vec![c.vk])),
        }
    }
    if groups.is_empty() {
        return None;
    }
    groups.sort_by_key(|g| g.0);
    let key = |vk| spell_chord(Chord { vk, modifiers: 0 });
    let rows = groups
        .into_iter()
        .map(|(_, a, mut vks)| {
            // Digits read 1..9 then 0, the keyboard's own order.
            vks.sort_by_key(|vk| vk.wrapping_sub(0x31));
            match (vks.len(), a.arity()) {
                (1, 0) => Row { key: key(vks[0]), verb: a.as_str().into() },
                (1, _) => Row { key: key(vks[0]), verb: crate::model::settings::spell_action(a) },
                (_, _) => Row {
                    key: format!("{}…{}", key(vks[0]), key(vks[vks.len() - 1])),
                    verb: format!("{} N", a.as_str()),
                },
            }
        })
        .collect();
    // The name of the key is stripped from a chord that carries a stand-in key.
    let title = spell_chord(Chord { vk: VK_A, modifiers: held });
    let title = title.strip_suffix("+A").unwrap_or(&title).to_string();
    Some(Sheet { title, rows })
}

/// Win or Alt, either hand: the keys whose bare release opens Start or the menu bar.
/// The hook, which cannot ask the machine, pairs this with the shell's mirror of
/// [`Machine::shown`].
pub fn is_win_or_alt(vk: u32) -> bool {
    matches!(vk, VK_LWIN | VK_RWIN | VK_MENU | VK_LMENU | VK_RMENU)
}

/// What the shell has to do after one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    Nothing,
    /// Draw this (new rows replace the old at once).
    Show(Sheet),
    Hide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Idle,
    Waiting { held: u32, since: u64 },
    Showing { held: u32 },
    /// A key was pressed: nothing shows until every modifier is released.
    Hidden,
}

/// **The facts that keep the sheet silent**, the ones the hook's gate already keeps: the
/// overview is open, KeyTip mode is on, the foreground window has `inhibit-binds`, or our own
/// window (the configurator) is in front.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Silence {
    pub overview: bool,
    pub keytips: bool,
    pub inhibits: bool,
    pub ours: bool,
}

impl Silence {
    fn any(self) -> bool {
        self.overview || self.keytips || self.inhibits || self.ours
    }
}

/// **The machine.** One per program, held by the shell.
#[derive(Clone, Debug)]
pub struct Machine {
    state: State,
    /// The last held set reported, so a key pressed under a set with no rows still counts.
    held: u32,
    silence: Silence,
    /// The sheet was shown since the last key press or full release. A silence or a hide
    /// is not a press, so it stays owed.
    shown: bool,
}

impl Default for Machine {
    fn default() -> Self {
        Machine::new()
    }
}

impl Machine {
    pub fn new() -> Machine {
        Machine { state: State::Idle, held: 0, silence: Silence::default(), shown: false }
    }

    /// Whether the sheet was shown since the last press: the shell mirrors this for the hook.
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// **Must this key release be masked?** True when the sheet was shown since the last
    /// press and the key is Win or Alt: the shell would otherwise open Start or the menu bar.
    pub fn masks_release(&self, vk: u32) -> bool {
        self.shown && is_win_or_alt(vk)
    }

    /// The moment the sheet is due, while it is waiting; the shell rings for it.
    pub fn deadline(&self) -> Option<u64> {
        match self.state {
            State::Waiting { since, .. } => Some(since + DELAY_MS),
            _ => None,
        }
    }

    /// The silencing facts, reported on any change. One arriving while waiting or showing
    /// ends the wait or hides the sheet until a full release.
    pub fn silenced(&mut self, silence: Silence) -> Out {
        self.silence = silence;
        if !silence.any() {
            return Out::Nothing;
        }
        let was_showing = matches!(self.state, State::Showing { .. });
        if matches!(self.state, State::Waiting { .. } | State::Showing { .. }) {
            self.state = State::Hidden;
        }
        if was_showing { Out::Hide } else { Out::Nothing }
    }

    /// The held modifier set changed (or is being reported again).
    pub fn held(&mut self, bindings: &Bindings, held: u32, now: u64) -> Out {
        self.held = held;
        let was_showing = matches!(self.state, State::Showing { .. });
        let hide = if was_showing { Out::Hide } else { Out::Nothing };
        if held == 0 {
            self.state = State::Idle;
            self.shown = false;
            return hide;
        }
        match self.state {
            State::Hidden => Out::Nothing,
            State::Waiting { held: h, .. } | State::Showing { held: h } if h == held => Out::Nothing,
            State::Showing { .. } => match sheet(bindings, held) {
                Some(s) => {
                    self.state = State::Showing { held };
                    self.shown = true;
                    Out::Show(s)
                }
                None => {
                    self.state = State::Idle;
                    Out::Hide
                }
            },
            _ => {
                self.state = match sheet(bindings, held) {
                    Some(_) if !self.silence.any() => State::Waiting { held, since: now },
                    _ => State::Idle,
                };
                Out::Nothing
            }
        }
    }

    /// The clock moved. `now - since >= DELAY_MS` shows the sheet.
    pub fn tick(&mut self, bindings: &Bindings, now: u64) -> Out {
        match self.state {
            State::Waiting { held, since } if now >= since + DELAY_MS => match sheet(bindings, held) {
                Some(s) => {
                    self.state = State::Showing { held };
                    self.shown = true;
                    Out::Show(s)
                }
                None => {
                    self.state = State::Idle;
                    Out::Nothing
                }
            },
            _ => Out::Nothing,
        }
    }

    /// A key was pressed or a chord fired while the modifiers were held.
    pub fn pressed(&mut self) -> Out {
        let was_showing = matches!(self.state, State::Showing { .. });
        self.shown = false;
        if self.held != 0 {
            self.state = State::Hidden;
        }
        if was_showing { Out::Hide } else { Out::Nothing }
    }
}
