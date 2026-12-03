//! **KeyTip mode**, the pure half (`.scratch/keytips/spec.md`): letter badges over the
//! foreground program's controls, and the short state between the chord and the click.
//!
//! What lives here is everything that can be decided without Win32 - the labels, the
//! alphabet, the keys the mode keeps, the Q3 rectangle filter, where a badge sits, and the
//! `Idle -> Scanning -> Showing -> Idle` machine. The shell owns the one [`Mode`] there is,
//! reads the live foreground, runs the UI Automation scan, draws and clicks. The layout
//! never hears of any of it: like close and minimize, the target is Windows' foreground and
//! not the model's focus.
//!
//! Targets are addressed by their **index in the scan's own list**. The shell keeps the
//! list (with its opaque handles) beside the mode; a scan id retires both at once.

use crate::model::events::Chord;
use crate::model::geom::Rect;
use crate::model::input::{SHIFT, VK_BACK, VK_ESCAPE};

/// win-vind's own `hintkeys`, home row first (`docs/agents/knowledge/keyboard-hint-click-win-vind.md`).
pub const DEFAULT_ALPHABET: &str = "asdghklqwertyuiopzxcvbnmfj";

/// The lowest virtual key an alphabet character can map to (`'0'`); bit `vk - BASE` of a
/// [`gate_keys`] mask is that key. `'0'..='Z'` is 43 codes, which fits a `u64`.
const BASE: u32 = 0x30;

/// **An alphabet as written, checked.** Lower-cased, repeats collapsed, and refused
/// (`None`) unless at least two distinct keys remain and every one is an ASCII letter or
/// digit.
///
/// Letters and digits only, because their virtual key *is* their upper-case ASCII code on
/// every layout - the key under `A` sends `0x41` whether the layout prints `a` or `ф` - so
/// a KeyTip stays typable after a layout switch and the model needs no keyboard layout to
/// check it. A punctuation key has no such constant.
pub fn alphabet(written: &str) -> Option<Vec<char>> {
    let mut out: Vec<char> = Vec::new();
    for c in written.chars() {
        if !c.is_ascii_alphanumeric() {
            return None;
        }
        let c = c.to_ascii_lowercase();
        if !out.contains(&c) {
            out.push(c);
        }
    }
    (out.len() >= 2).then_some(out)
}

fn vk_of(c: char) -> u32 {
    c.to_ascii_uppercase() as u32
}

/// The alphabet's keys as the bit mask the hook's [`crate::model::input::Gate`] carries.
/// Never zero for an alphabet [`alphabet`] accepted, which is how zero can mean "mode down".
pub fn gate_keys(alphabet: &[char]) -> u64 {
    alphabet.iter().fold(0, |m, c| m | 1 << (vk_of(*c) - BASE))
}

/// **Whether the mode keeps this chord**: an alphabet key bare or with Shift, or a bare
/// Backspace or Esc. Everything else ends the mode and goes where it was going (Q10).
pub fn consumes(keys: u64, chord: Chord) -> bool {
    let letter = (BASE..BASE + 64).contains(&chord.vk) && keys & 1 << (chord.vk - BASE) != 0;
    match chord.modifiers {
        0 => letter || chord.vk == VK_BACK || chord.vk == VK_ESCAPE,
        SHIFT => letter,
        _ => false,
    }
}

/// **`n` distinct labels of one length** over the alphabet: the shortest `L` with
/// `k^L >= n`, label `i` being `i` written in base `k`, most significant letter first.
pub fn labels(n: usize, alphabet: &[char]) -> Vec<String> {
    let k = alphabet.len();
    if n == 0 || k < 2 {
        return Vec::new();
    }
    let mut len = 1;
    let mut room = k;
    while room < n {
        room *= k;
        len += 1;
    }
    (0..n)
        .map(|mut i| {
            let mut s = vec![alphabet[0]; len];
            for slot in s.iter_mut().rev() {
                *slot = alphabet[i % k];
                i /= k;
            }
            s.into_iter().collect()
        })
        .collect()
}

/// **Q3's geometric half**: a control earns a KeyTip only when its rectangle is non-empty
/// and lies wholly inside its window. Screen coordinates may be negative - a monitor left
/// of the primary one lives there.
pub fn earns_keytip(control: Rect, window: Rect) -> bool {
    control.w > 0.0
        && control.h > 0.0
        && control.x >= window.x
        && control.y >= window.y
        && control.x + control.w <= window.x + window.w
        && control.y + control.h <= window.y + window.h
}

/// **Where a badge of `size` goes**: its control's top-left corner (Q12, so the control's
/// own caption stays readable), pushed back inside the monitor.
pub fn badge_at(control: Rect, size: (f64, f64), monitor: Rect) -> (f64, f64) {
    let x = control.x.min(monitor.x + monitor.w - size.0).max(monitor.x);
    let y = control.y.min(monitor.y + monitor.h - size.1).max(monitor.y);
    (x, y)
}

/// What the shell has to do after one step of the mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Nothing,
    /// The badges changed - drawn, or the prefix moved.
    Redraw,
    /// Click this target's centre, with the right button when `right`. The mode is down.
    Click { target: usize, right: bool },
    /// The scan found nothing: show "No controls" (Q14). The mode is down.
    Empty,
    /// The mode went down with nothing to do; take the badges away.
    Ended,
}

/// One key, answered: whether the hook kept it, and what follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub consumed: bool,
    pub out: Out,
}

#[derive(Clone, Debug, PartialEq)]
enum State {
    Idle,
    Scanning { scan: u64 },
    Showing { prefix: String, labels: Vec<String> },
}

/// **The mode itself.** One per program, held by the shell.
#[derive(Clone, Debug)]
pub struct Mode {
    alphabet: Vec<char>,
    state: State,
    /// The last scan id handed out. Ids only grow, so an old one can never come back.
    scan: u64,
}

impl Mode {
    pub fn new(alphabet: Vec<char>) -> Mode {
        Mode {
            alphabet,
            state: State::Idle,
            scan: 0,
        }
    }

    /// A new alphabet, from the configurator. Takes effect at the next chord.
    pub fn set_alphabet(&mut self, alphabet: Vec<char>) {
        self.alphabet = alphabet;
    }

    pub fn active(&self) -> bool {
        self.state != State::Idle
    }

    /// The keys the hook's gate keeps right now - zero while the mode is down.
    pub fn gate_keys(&self) -> u64 {
        match self.active() {
            true => gate_keys(&self.alphabet),
            false => 0,
        }
    }

    /// The chord: a new scan, whose id the result has to carry.
    pub fn start(&mut self) -> u64 {
        self.scan += 1;
        self.state = State::Scanning { scan: self.scan };
        self.scan
    }

    /// The scan's result, as the targets' screen rectangles in the scan's own order.
    /// Labels go out in reading order - top to bottom, then left to right - and
    /// [`Mode::labels`] reads back in the scan's order. A stale scan is dropped.
    pub fn scanned(&mut self, scan: u64, targets: &[Rect]) -> Out {
        if self.state != (State::Scanning { scan }) {
            return Out::Nothing;
        }
        if targets.is_empty() {
            self.state = State::Idle;
            return Out::Empty;
        }
        let mut order: Vec<usize> = (0..targets.len()).collect();
        order.sort_by(|a, b| {
            let (a, b) = (targets[*a], targets[*b]);
            a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x))
        });
        let mut labels = vec![String::new(); targets.len()];
        for (label, target) in self::labels(targets.len(), &self.alphabet).into_iter().zip(order) {
            labels[target] = label;
        }
        self.state = State::Showing {
            prefix: String::new(),
            labels,
        };
        Out::Redraw
    }

    /// The deadline passed for `scan`. `true` when it was still the one running - the mode
    /// is then down and "No controls" shows (Q11, Q14).
    pub fn expire(&mut self, scan: u64) -> bool {
        if self.state != (State::Scanning { scan }) {
            return false;
        }
        self.state = State::Idle;
        true
    }

    /// A mouse button or a foreground change. `true` when there was a mode to end.
    pub fn interrupt(&mut self) -> bool {
        let was = self.active();
        self.state = State::Idle;
        was
    }

    /// One chord the hook queued while the mode was up.
    pub fn key(&mut self, chord: Chord) -> Key {
        let keys = gate_keys(&self.alphabet);
        if self.state == State::Idle {
            return Key { consumed: false, out: Out::Nothing };
        }
        if !consumes(keys, chord) || chord.vk == VK_ESCAPE {
            self.state = State::Idle;
            return Key {
                consumed: chord.vk == VK_ESCAPE && chord.modifiers == 0,
                out: Out::Ended,
            };
        }
        let held = Key { consumed: true, out: Out::Nothing };
        let State::Showing { prefix, labels } = &mut self.state else {
            // Scanning: nothing is on screen to type at yet.
            return held;
        };
        if chord.vk == VK_BACK {
            return match prefix.pop() {
                Some(_) => Key { consumed: true, out: Out::Redraw },
                None => held,
            };
        }
        let typed = format!("{prefix}{}", (chord.vk as u8 as char).to_ascii_lowercase());
        if let Some(target) = labels.iter().position(|l| *l == typed) {
            self.state = State::Idle;
            return Key {
                consumed: true,
                out: Out::Click { target, right: chord.modifiers == SHIFT },
            };
        }
        if labels.iter().any(|l| l.starts_with(&typed)) {
            *prefix = typed;
            return Key { consumed: true, out: Out::Redraw };
        }
        held
    }

    /// The typed letters, for the badges to dim.
    pub fn prefix(&self) -> &str {
        match &self.state {
            State::Showing { prefix, .. } => prefix,
            _ => "",
        }
    }

    /// Every target's label, in the scan's order - empty unless the badges are up.
    pub fn labels(&self) -> &[String] {
        match &self.state {
            State::Showing { labels, .. } => labels,
            _ => &[],
        }
    }
}
