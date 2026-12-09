//! The binding table: **full chords in, actions out**, and the swallow verdict the
//! low-level hook needs synchronously.
//!
//! Settled by issue `02-keyboard-interception-limits.md` and its comment from `12`:
//!
//! * **There is no modifier concept.** The table is flat and every binding is a
//!   *complete* key combination. `Alt+Left` and `Alt+Shift+Left` are two unrelated
//!   rows; matching is equality on the whole chord, so a chord with one extra key held
//!   is simply a different chord and, unless it is bound too, not ours.
//! * **The defaults are a convention, not a mechanism.** They were Win-based in v0 and
//!   are Alt-based now, and the move cost this module nothing but its values: a user
//!   who wants either key back rewrites the rows and nothing else changes.
//! * **The masking key is a parameter, never a constant.** `0xE8` is unassigned today;
//!   Microsoft assigned meaning to `0x07` in Windows 10 1909 after years of it being
//!   safe, so the number has to be movable ([AHK] `A_MenuMaskKey`).
//!
//! The table's own grammar, which is the whole of what a user has to learn: **`Alt+X`**
//! addresses focus, **`Alt+Shift+X`** the same thing a column at a time, **`Ctrl+Alt+X`**
//! the same thing a window at a time.
//!
//! This module is pure. The hook reads the table from its own thread and answers in the
//! callback without blocking - that is the whole reason [`Verdict`] exists as a value
//! rather than as a round trip to the model.
//!
//! [`Bindings::lookup`] is the **whole keyboard gate**, not the table alone: the five
//! ordered rules that decide whether a chord is the program's or the application's are its
//! rows, so the order is proved by tests instead of defended by comments in a callback.
//! The one rule that stays in the hook is deafness, and [`Verdict`] says why.

use std::collections::HashMap;

use crate::model::actions::Action;
use crate::model::events::Chord;
use crate::model::keytip;

/// The modifier bits of [`Chord::modifiers`]. Left and right keys collapse into one bit
/// each: nothing in the default table distinguishes them, and a user who binds one hand
/// of the keyboard would be surprised when the other did nothing.
pub const WIN: u32 = 1 << 0;
pub const CTRL: u32 = 1 << 1;
pub const ALT: u32 = 1 << 2;
pub const SHIFT: u32 = 1 << 3;

/// Virtual key codes used by the default table. Spelled out here because the model may
/// not `use windows::...` - these are the OS's numbers, not our own.
pub const VK_LEFT: u32 = 0x25;
pub const VK_UP: u32 = 0x26;
pub const VK_RIGHT: u32 = 0x27;
pub const VK_DOWN: u32 = 0x28;
/// PageUp and PageDown, under the names Windows gives them.
pub const VK_PRIOR: u32 = 0x21;
pub const VK_NEXT: u32 = 0x22;
pub const VK_HOME: u32 = 0x24;
pub const VK_END: u32 = 0x23;
pub const VK_TAB: u32 = 0x09;
pub const VK_ESCAPE: u32 = 0x1B;
/// Backspace, under Windows' own name for it.
pub const VK_BACK: u32 = 0x08;
pub const VK_RETURN: u32 = 0x0D;
pub const VK_DELETE: u32 = 0x2E;
pub const VK_F4: u32 = 0x73;
pub const VK_SHIFT: u32 = 0x10;
pub const VK_CONTROL: u32 = 0x11;
/// Alt, under Windows' own name for it.
pub const VK_MENU: u32 = 0x12;
pub const VK_LWIN: u32 = 0x5B;
pub const VK_RWIN: u32 = 0x5C;
pub const VK_LSHIFT: u32 = 0xA0;
pub const VK_RSHIFT: u32 = 0xA1;
pub const VK_LCONTROL: u32 = 0xA2;
pub const VK_RCONTROL: u32 = 0xA3;
pub const VK_LMENU: u32 = 0xA4;
pub const VK_RMENU: u32 = 0xA5;
pub const VK_A: u32 = 0x41;
pub const VK_C: u32 = 0x43;
pub const VK_D: u32 = 0x44;
pub const VK_E: u32 = 0x45;
pub const VK_F: u32 = 0x46;
pub const VK_H: u32 = 0x48;
pub const VK_L: u32 = 0x4C;
pub const VK_M: u32 = 0x4D;
pub const VK_P: u32 = 0x50;
pub const VK_Q: u32 = 0x51;
pub const VK_R: u32 = 0x52;
pub const VK_T: u32 = 0x54;
pub const VK_V: u32 = 0x56;
pub const VK_W: u32 = 0x57;
pub const VK_X: u32 = 0x58;
pub const VK_SPACE: u32 = 0x20;
pub const VK_OEM_COMMA: u32 = 0xBC;
pub const VK_OEM_PLUS: u32 = 0xBB;
pub const VK_OEM_MINUS: u32 = 0xBD;
pub const VK_ADD: u32 = 0x6B;
pub const VK_SUBTRACT: u32 = 0x6D;
/// The slash key, under Windows' own name for it. Config spells it `Slash`.
pub const VK_OEM_2: u32 = 0xBF;
/// The period key. Config spells it `Period`.
pub const VK_OEM_PERIOD: u32 = 0xBE;

/// The digit row, in the order the **index verbs** walk it: `1` is index 1 and `0` is
/// index 10, which is how a keyboard has always numbered ten of anything. A letter or a
/// digit *is* its uppercase ASCII code in Windows' VK table, so this is arithmetic
/// rather than a table.
pub fn vk_digit(n: u8) -> u32 {
    0x30 + (n % 10) as u32
}

/// The masking key's default. Injected between the Win or Alt keydown we swallowed and
/// the keyup the shell will see, so no menu opens: "if the system was to detect only a
/// Win or Alt keydown and keyup with no intervening keypress, it would usually activate
/// a menu" ([AHK]). GlazeWM has no masking and has exactly that bug.
pub const DEFAULT_MASK_VK: u32 = 0xE8;

/// **Everything the callback knows before it asks**, in one record - the shape the
/// pointer's [`crate::model::pointer::verdict`] already has, so two devices are read the
/// same way. Each field is one atomic the hook thread loads; nothing here is a fact about
/// a window of *ours* (see [`Verdict`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gate {
    /// The recorder is armed: the next chord belongs to the configurator, whatever it
    /// is, and is not run (ticket 44).
    pub recording: bool,
    /// An overview session is up, which is the whole gate on `Esc` (ticket 37) and on
    /// the bare arrows and `Enter` that walk it ([`OVERVIEW_KEYS`]).
    pub overview_open: bool,
    /// The foreground window's rule hands it every chord we own - `inhibit-binds`, the
    /// declared escape hatch for the Alt convention (ticket 22).
    pub inhibits: bool,
    /// KeyTip mode is up, and these are its alphabet's keys
    /// ([`crate::model::keytip::gate_keys`]); zero while it is down.
    pub keytips: u64,
    /// A content drag is open: `Esc` ends it, so the hook reports it - and leaves it
    /// for the source application, whose own drag loop `Esc` cancels.
    pub content_drag: bool,
}

/// What the hook does with one chord. Computed from the table and the [`Gate`] alone,
/// with no lock and no allocation, because the callback has a ~300 ms budget before
/// Windows removes the hook without saying so.
///
/// The default - every field false - is "not ours": the application gets the chord
/// untouched.
///
/// **Deafness is not in here and must not be.** While a window of *ours* holds the
/// foreground the keyboard is that window's, whole; that is a fact about our own windows,
/// told first-hand by the window's own procedure, and the model may no more learn it than
/// the pointer's verdict may. The hook applies it, below [`Verdict::record`] and above
/// everything else - which is the recorder's precedence over deafness, and the reason a
/// chord carrying `Win` is recordable at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    /// Ours: the application never sees the chord.
    pub swallow: bool,
    /// Store it in the recorder's slot. Recorded chords are never queued - the program's
    /// own chords are recordable precisely because this answer outranks the table.
    pub record: bool,
    /// Leave it on the queue for the thread that pumps.
    pub queue: bool,
    /// The chord holds Win or Alt, so the masking key has to be injected before the
    /// callback returns.
    pub mask: bool,
    /// KeyTip mode is up and this chord is not one of its keys: the mode ends. Said
    /// beside the verdict and never by queueing the chord, because a chord the rows hand
    /// to the application must not also run as ours.
    pub ends_keytips: bool,
}

/// The flat chord table.
#[derive(Clone, Debug, PartialEq)]
pub struct Bindings {
    table: HashMap<Chord, Action>,
    /// The masking key's virtual key code. Config, not a constant - see the module doc.
    pub mask_vk: u32,
}

impl Default for Bindings {
    fn default() -> Self {
        Self::new()
    }
}

impl Bindings {
    /// **The default table, in the Win convention** - niri's Super, on the key Windows
    /// keyboards have for it. Config overwrites any row.
    ///
    /// The grammar is three rows deep: `Win` acts on focus, `Win+Shift` carries the
    /// column, `Ctrl+Win` carries the window. Alt stays with the applications, so Back
    /// and Forward keep working in browsers and Explorer.
    ///
    /// The price is the shell's own Win chords: Snap on `Win+arrows`, `Win+A`, `Win+V`,
    /// `Win+H`, `Win+D`, `Win+X` and the taskbar's `Win+digit` are ours while NiriWin
    /// runs. `Win+L` and `Win+G` cannot be taken at all. The masking key keeps a
    /// swallowed Win from opening Start.
    ///
    /// **Some verbs ship with no default spelling at all** - `toggle-full-width`, the two
    /// window-to-monitor moves, the two monitor-focus verbs, `focus-workspace-previous`,
    /// `expand-column-to-available-width`, `switch-focus-between-floating-and-tiling`,
    /// `toggle-launcher`, and the index forms of `focus-column` and `focus-monitor`. They
    /// stay nameable, because the dictionary is the action list and not these rows.
    pub fn new() -> Bindings {
        let mut b = Bindings {
            table: HashMap::new(),
            mask_vk: DEFAULT_MASK_VK,
        };
        // The strip's horizontal axis: focus with Win, carry the column with Shift.
        b.bind(chord(WIN, VK_LEFT), Action::FocusColumnLeft);
        b.bind(chord(WIN, VK_RIGHT), Action::FocusColumnRight);
        b.bind(chord(WIN | SHIFT, VK_LEFT), Action::MoveColumnLeft);
        b.bind(chord(WIN | SHIFT, VK_RIGHT), Action::MoveColumnRight);
        // Inside the column, on the page keys - the vertical arrows belong to the
        // workspace axis, which is the other vertical thing in the program.
        b.bind(chord(WIN, VK_PRIOR), Action::FocusWindowUp);
        b.bind(chord(WIN, VK_NEXT), Action::FocusWindowDown);
        // The same two keys a window at a time, on the third row of the grammar.
        b.bind(chord(CTRL | WIN, VK_PRIOR), Action::MoveWindowUp);
        b.bind(chord(CTRL | WIN, VK_NEXT), Action::MoveWindowDown);
        // The ends of the strip, on the keys that have meant "the ends" since teletypes.
        b.bind(chord(WIN, VK_HOME), Action::FocusColumnFirst);
        b.bind(chord(WIN, VK_END), Action::FocusColumnLast);
        b.bind(chord(WIN | SHIFT, VK_HOME), Action::MoveColumnToFirst);
        b.bind(chord(WIN | SHIFT, VK_END), Action::MoveColumnToLast);
        // The workspace axis, one grammar over three sizes of payload: nothing, the
        // column, the window.
        b.bind(chord(WIN, VK_UP), Action::WorkspaceUp);
        b.bind(chord(WIN, VK_DOWN), Action::WorkspaceDown);
        b.bind(chord(WIN | SHIFT, VK_UP), Action::MoveColumnToWorkspaceUp);
        b.bind(
            chord(WIN | SHIFT, VK_DOWN),
            Action::MoveColumnToWorkspaceDown,
        );
        b.bind(
            chord(WIN | SHIFT, VK_PRIOR),
            Action::MoveWindowToWorkspaceUp,
        );
        b.bind(
            chord(WIN | SHIFT, VK_NEXT),
            Action::MoveWindowToWorkspaceDown,
        );
        // Across the seam. Only the column moves have a default spelling; the window
        // pair is nameable and unbound, which is the dictionary's whole point.
        b.bind(chord(WIN | SHIFT, VK_M), Action::MoveColumnToMonitorRight);
        b.bind(chord(CTRL | WIN, VK_M), Action::MoveColumnToMonitorLeft);
        // **Column membership, one hand per key**: the comma leans left and the period
        // leans right, which is the whole mnemonic, and Shift expels. The plain key is
        // niri's consume-or-expel (the owner's call, 2026-12-08): the window the user is on
        // goes into the neighbour on that side, focus and all, or out of a shared column.
        // The pull verbs (`consume-window-from-left/right`) stay nameable, unbound.
        b.bind(chord(WIN, VK_OEM_COMMA), Action::ConsumeOrExpelWindowLeft);
        b.bind(chord(WIN, VK_OEM_PERIOD), Action::ConsumeOrExpelWindowRight);
        b.bind(chord(WIN | SHIFT, VK_OEM_COMMA), Action::ExpelWindowToLeft);
        b.bind(chord(WIN | SHIFT, VK_OEM_PERIOD), Action::ExpelWindowToRight);
        // The display mode. The same focus pair above then switches the visible tab,
        // because the visible tab *is* the column's focused window.
        b.bind(chord(WIN, VK_W), Action::ToggleTabbed);
        // The floating layer: the window's own move, then the layer's sink on the same
        // key with Shift, the way every other pair in this table works.
        b.bind(chord(WIN, VK_F), Action::ToggleWindowFloating);
        b.bind(chord(WIN | SHIFT, VK_F), Action::ToggleFloatingLayer);
        b.bind(chord(CTRL | WIN, VK_F), Action::FullscreenWindow);
        // The pin, on its own initial, and the keyboard's way in and out of the layer.
        // Both address the window under focus, so both sit on the first row of the
        // grammar; the switch between them ships unbound.
        b.bind(chord(WIN, VK_P), Action::ToggleWindowPinned);
        // The shelf on Win+V, where Windows keeps its clipboard history.
        b.bind(chord(WIN, VK_V), Action::ToggleShelfPanel);
        b.bind(chord(WIN, VK_A), Action::ToggleOverview);
        // The Frame shell's drawers (ADR 0009): D for the dashboard, X for the session
        // menu ("exit"). The launcher has no chord: Win+Space is the input language.
        b.bind(chord(WIN, VK_D), Action::ToggleDashboard);
        b.bind(chord(WIN, VK_X), Action::ToggleSession);
        b.bind(chord(WIN, VK_H), Action::KeytipClick);
        // The width cycle. `toggle-full-width` has no row: the cycle walks a column up
        // to full width on its own, and the toggle is one config line away.
        b.bind(chord(WIN, VK_T), Action::WidthWider);
        b.bind(chord(WIN | SHIFT, VK_T), Action::WidthNarrower);
        b.bind(chord(WIN | SHIFT, VK_R), Action::ResetColumnWidth);
        b.bind(chord(WIN, VK_C), Action::CenterColumn);
        // **The two requests to reality.** Ours over any foreground, managed or not: a
        // full-screen game is a window the person is looking at like any other, and the
        // shell strikes it directly when the model has never heard of it.
        b.bind(chord(WIN | SHIFT, VK_Q), Action::CloseWindow);
        b.bind(chord(WIN, VK_M), Action::MinimizeWindow);
        b.bind(chord(WIN | SHIFT, VK_E), Action::Exit);
        // **The digit row, three grammars deep**: the same `Win` / `Win+Shift` /
        // `Ctrl+Win` division as the arrows, over an index instead of a direction. The
        // index inside the action is 0-based; the digit the user presses is not, which
        // is the whole of why `1` binds `FocusWorkspace(0)`.
        for n in 1..=10u8 {
            let vk = vk_digit(n);
            b.bind(chord(WIN, vk), Action::FocusWorkspace(n - 1));
            b.bind(chord(WIN | SHIFT, vk), Action::MoveColumnToWorkspace(n - 1));
            b.bind(chord(CTRL | WIN, vk), Action::MoveWindowToWorkspace(n - 1));
        }
        b
    }

    /// An empty table. Every chord passes through - which is what "NiriWin took nothing
    /// from me" has to be spellable as.
    pub fn empty() -> Bindings {
        Bindings {
            table: HashMap::new(),
            mask_vk: DEFAULT_MASK_VK,
        }
    }

    /// Line-by-line override, which is the only way the config needs to work.
    pub fn bind(&mut self, chord: Chord, action: Action) {
        self.table.insert(chord, action);
    }

    pub fn unbind(&mut self, chord: Chord) {
        self.table.remove(&chord);
    }

    /// Every row, as they stand. The config drives its override loop off this to find
    /// the spellings a verb already has - the *names* it may be given come from the
    /// action list instead ([`crate::model::actions::ALL`]), because a verb with no
    /// row here is still a verb.
    pub fn rows(&self) -> impl Iterator<Item = (Chord, Action)> + '_ {
        self.table.iter().map(|(c, a)| (*c, *a))
    }

    pub fn len(&self) -> usize {
        self.table.len()
    }

    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    /// What the *model* does with a chord that already reached it. Only swallowed
    /// chords ever arrive, so the managed test has already been made.
    pub fn action(&self, chord: Chord) -> Option<Action> {
        self.table.get(&chord).copied()
    }

    /// **What the hook does with a chord**, decided synchronously in the callback: the
    /// five ordered rules as one truth table, and the order is the whole of what the
    /// table says.
    ///
    /// The order, top to bottom, and why each row sits where it does:
    ///
    /// 1. **The recorder**, above everything. The configurator holds the foreground while
    ///    it is armed, so every rule below would hand the chord on - and a chord carrying
    ///    `Win` would then go to the shell and never reach our window at all. It sits
    ///    above the hook's deafness rule too, which is the only reason the program's own
    ///    chords can be recorded instead of run.
    /// 2. *(Deafness, in the hook - see [`Verdict`].)* Then **KeyTip mode**: its alphabet,
    ///    Backspace and Esc are its own, and every other chord keeps the verdict the rows
    ///    below give it and ends the mode.
    /// 3. **`Esc`, the bare arrows and `Enter` while overview is up**, and only then
    ///    ([`OVERVIEW_KEYS`]). Deliberately not rows of the flat table: whole-chord
    ///    matching means such a row would swallow them globally and always (ticket 37).
    /// 4. **`inhibit-binds`**, all at once and below overview's `Esc`. `Esc` on its own is
    ///    in no table and belongs to no rule, and a session a person can raise but not
    ///    lower is a trap the escape hatch must not set.
    /// 5. **The masking key**, which is the hook's own injection and never anyone's chord
    ///    ([`conflict`] says the same thing to the user).
    /// 6. **The table.** Full-chord matching: equality on `(vk, modifiers)`, so holding
    ///    one extra modifier makes a different chord, and an unbound chord reaches the
    ///    application exactly as if NiriWin were not running.
    pub fn lookup(&self, chord: Chord, gate: Gate) -> Verdict {
        if gate.recording {
            return Verdict {
                swallow: true,
                record: true,
                ..Verdict::default()
            };
        }
        // **KeyTip mode** (`.scratch/keytips/spec.md` R5): its own keys are swallowed and
        // queued; any other chord gets the verdict it would have had anyway, and ends the
        // mode on its way to wherever it was going.
        if gate.keytips != 0 {
            if keytip::consumes(gate.keytips, chord) {
                return Verdict {
                    swallow: true,
                    queue: true,
                    ..Verdict::default()
                };
            }
            return Verdict {
                ends_keytips: true,
                ..self.lookup(chord, Gate { keytips: 0, ..gate })
            };
        }
        if gate.overview_open && chord.modifiers == 0 && OVERVIEW_KEYS.contains(&chord.vk) {
            // No Win and no Alt, so there is nothing to mask.
            return Verdict {
                swallow: true,
                queue: true,
                ..Verdict::default()
            };
        }
        if gate.content_drag && chord.modifiers == 0 && chord.vk == VK_ESCAPE {
            return Verdict {
                queue: true,
                ..Verdict::default()
            };
        }
        if gate.inhibits {
            return Verdict::default();
        }
        if chord.vk == self.mask_vk {
            return Verdict::default();
        }
        match self.table.get(&chord).copied() {
            Some(_) => Verdict {
                swallow: true,
                queue: true,
                // Win *or* Alt: a swallowed keydown/keyup pair with nothing between it
                // opens the Start menu for one and the window's menu bar for the other,
                // and the whole default table is Alt-based now.
                mask: chord.modifiers & (WIN | ALT) != 0,
                ..Verdict::default()
            },
            // **Overview owns the keyboard**: what is no binding is eaten, so typing never
            // reaches a hidden window. `Win` chords stay the shell's (`Win+L`).
            None if gate.overview_open && chord.modifiers & WIN == 0 => Verdict {
                swallow: true,
                mask: chord.modifiers & ALT != 0,
                ..Verdict::default()
            },
            None => Verdict::default(),
        }
    }
}

/// **The keys overview takes bare**, and only while it is up: `Esc` leaves, `Enter`
/// leaves where the frame is, and the arrows walk the frame - left and right along the
/// strip, up and down the workspaces - and `=`/`+` and `-`, on the main block or the
/// numpad, zoom the canvas. With no modifier there is nothing to mask.
pub const OVERVIEW_KEYS: [u32; 10] = [
    VK_ESCAPE, VK_RETURN, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_OEM_PLUS, VK_OEM_MINUS, VK_ADD, VK_SUBTRACT,
];

/// **What overview's own window does with a key that reached it**: the bare keys above and
/// every row of the table are run; anything else is the window's to drop. The masking key is
/// nobody's chord here either.
pub fn overview_takes(table: &Bindings, chord: Chord) -> bool {
    (chord.modifiers == 0 && OVERVIEW_KEYS.contains(&chord.vk))
        || (chord.vk != table.mask_vk && table.action(chord).is_some())
}

/// **Whether a modifier's release gets a masking key** of its own. Win or Alt only (their bare
/// release opens Start or the menu bar), and only when the hand used the key since it went
/// down: the chord sheet showed, or a mouse gesture took it. The mask sent at the gesture's
/// press is not enough on its own: after a Win+drag through the system move loop the shell
/// still opened Start on the release.
pub fn release_needs_mask(vk: u32, sheet_shown: bool, pointer_took: bool) -> bool {
    (sheet_shown || pointer_took) && crate::model::chord_sheet::is_win_or_alt(vk)
}

/// A chord, the short way.
pub fn chord(modifiers: u32, vk: u32) -> Chord {
    Chord { vk, modifiers }
}

// ------------------------------------------------------------------ what a chord costs

/// **What was already true about a chord** the moment the user pressed it into the
/// configurator's recorder, or typed it there by hand (ticket 44).
///
/// Three classes and no fourth, because there are exactly three different things a person
/// can *do* about one:
///
/// * [`Conflict::Bound`] is the only class they can resolve from where they stand, and the
///   resolution is the press itself - the recorder forbids nothing, so pressing a chord
///   that is already ours takes it over and the verb that had it is left with none.
/// * [`Conflict::Shell`] is bindable at a price, and the price is the whole of what there
///   is to say: while this program runs, that piece of Windows is gone.
/// * [`Conflict::Unreachable`] cannot be bound at either end. Nothing the user types makes
///   the callback see a key it never sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    /// The chord runs this verb today.
    Bound(Action),
    /// Windows' own, with the reason spelled for a person.
    Shell(&'static str),
    /// It never arrives at the hook, and the reason why.
    Unreachable(&'static str),
}

/// The named chords the **shell** keeps that a low-level hook can still take away. Whole
/// chords, like every other row in this module: `Alt+Tab` and `Alt+Shift+Tab` are two rows
/// because they are two chords.
///
/// Short and named on purpose. The Windows key is handled by the sentence below instead of
/// by twenty-six rows, and the list here is only the chords a person is actually likely to
/// reach for - a registry of every accelerator Windows ships would be a second thing to
/// keep in sync with an OS nobody here controls.
const SHELL_OWNED: [(u32, u32, &str); 6] = [
    (ALT, VK_TAB, "Alt+Tab is the window switcher"),
    (ALT | SHIFT, VK_TAB, "Alt+Shift+Tab is the window switcher"),
    (ALT, VK_F4, "Alt+F4 closes the foreground window"),
    (ALT, VK_ESCAPE, "Alt+Esc cycles windows"),
    (CTRL, VK_ESCAPE, "Ctrl+Esc opens Start"),
    (CTRL | SHIFT, VK_ESCAPE, "Ctrl+Shift+Esc opens Task Manager"),
];

/// **One chord, classified** - a pure query over the table that would hold it, and
/// therefore the whole of what a test has to drive.
///
/// One verdict and never a list. `Unreachable` outranks everything, because a chord that
/// never reaches the callback is not really bound to anything and cannot really be taken
/// from the shell either; `Bound` outranks `Shell`, because it is the one class the person
/// can resolve without leaving the row they are looking at.
pub fn conflict(bindings: &Bindings, chord: Chord) -> Option<Conflict> {
    // **The masking key, which is the hook's own** (`keyboard::ours` returns on it before
    // it ever looks the chord up). It is config and not a constant, so the question is
    // asked of the table rather than of `DEFAULT_MASK_VK`: move the masking key and this
    // verdict moves with it.
    if chord.vk == bindings.mask_vk {
        return Some(Conflict::Unreachable(
            "it is the masking key, which the hook steps over",
        ));
    }
    // The two the system takes before any hook exists: `Win+L` goes to Winlogon and
    // `Ctrl+Alt+Del` is the secure attention sequence, which no process may see.
    if (chord.modifiers == WIN && chord.vk == VK_L)
        || (chord.modifiers == CTRL | ALT && chord.vk == VK_DELETE)
    {
        return Some(Conflict::Unreachable(
            "Windows takes it before any hook is called",
        ));
    }
    if let Some(action) = bindings.action(chord) {
        return Some(Conflict::Bound(action));
    }
    // **The Windows key is the shell's whole space**, said once instead of listed. That is
    // Microsoft's own rule and it is also the reason the default table left the Win
    // convention behind in v1: a chord under that key is borrowed, never owned.
    if chord.modifiers & WIN != 0 {
        return Some(Conflict::Shell("the Windows key belongs to the shell"));
    }
    SHELL_OWNED
        .iter()
        .find(|(m, vk, _)| *m == chord.modifiers && *vk == chord.vk)
        .map(|(_, _, why)| Conflict::Shell(why))
}
