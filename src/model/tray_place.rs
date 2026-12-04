//! **Which tray icons the Frame's bar shows** (`.scratch/frame-fixes/spec.md` §4). Pure: the
//! mode, the pinned and hidden lists, and where an icon goes. A program is named by its
//! executable's file name in lower case; one icon by [`entry`] (`program.exe#id`). A bare
//! program name, as older lists hold, covers every icon of that program.
//!
//! ```toml
//! [frame]
//! tray-mode = "all"        # all | pinned | chosen
//! tray-pinned = []         # pinned: these in the bar, the rest under the curtain
//! tray-hidden = []         # chosen: these not shown at all
//! tray-order = []          # the order the owner dragged them into; the rest after, as hosted
//! ```

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    All,
    Pinned,
    Chosen,
}

pub const MODES: [&str; 3] = ["all", "pinned", "chosen"];

impl Mode {
    pub fn word(self) -> &'static str {
        MODES[self as usize]
    }
    pub fn parse(word: &str) -> Option<Mode> {
        [Mode::All, Mode::Pinned, Mode::Chosen].into_iter().find(|m| m.word().eq_ignore_ascii_case(word.trim()))
    }
}

/// Where an icon goes: the bar, the curtain's popout, or nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Bar,
    Curtain,
    Nowhere,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tray {
    pub mode: Mode,
    pub pinned: Vec<String>,
    pub hidden: Vec<String>,
    /// Entries in the order they stand; an icon not listed comes after, in the host's order.
    pub order: Vec<String>,
}

impl Tray {
    /// Where an icon goes, by its [`entry`] (or a bare program name). Pinned mode ignores the
    /// hidden list, chosen mode the pinned one.
    pub fn place(&self, entry: &str) -> Place {
        self.place_in(self.mode, entry)
    }

    /// [`Tray::place`] under `mode` instead of this one's own.
    pub fn place_in(&self, mode: Mode, entry: &str) -> Place {
        let name = name(entry);
        match mode {
            Mode::All => Place::Bar,
            Mode::Pinned if listed(&self.pinned, &name) => Place::Bar,
            Mode::Pinned => Place::Curtain,
            Mode::Chosen if listed(&self.hidden, &name) => Place::Nowhere,
            Mode::Chosen => Place::Bar,
        }
    }

    /// The names either list holds that match no icon among `present` (entries), in list
    /// order, once each.
    pub fn absent(&self, present: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for n in self.pinned.iter().chain(&self.hidden) {
            let here = present.iter().any(|p| p == n || program(p) == n);
            if !here && !out.contains(n) {
                out.push(n.clone());
            }
        }
        out
    }
}

/// A program's name as the lists hold it: its executable's file name, lower case.
pub fn name(exe: &str) -> String {
    exe.rsplit(['\\', '/']).next().unwrap_or("").trim().to_lowercase()
}

/// One icon's name in the lists: its program's and the icon's own id (its GUID, or its uID
/// when it has none) - `explorer.exe#7820c3a3...`. Explorer alone hosts many system icons.
pub fn entry(exe: &str, id: &str) -> String {
    format!("{}#{}", name(exe), id.trim().to_lowercase())
}

/// The program part of an entry: `explorer.exe#1` -> `explorer.exe`.
pub fn program(entry: &str) -> &str {
    entry.split('#').next().unwrap_or(entry)
}

/// Whether `list` names the icon itself or (an older, whole-program line) its program.
pub fn listed(list: &[String], entry: &str) -> bool {
    list.iter().any(|n| n == entry || n == program(entry))
}

/// `list` with the icon `entry` flipped. A whole-program line among it is split first into
/// `siblings` (that program's icons present now), so only this one icon changes.
pub fn toggle(list: &[String], entry: &str, siblings: &[String]) -> Vec<String> {
    let entry = entry.trim().to_lowercase();
    let prog = program(&entry).to_string();
    let mut list: Vec<String> = list.to_vec();
    if prog != entry {
        if let Some(i) = list.iter().position(|n| *n == prog) {
            list.remove(i);
            for s in siblings.iter().rev() {
                if !list.contains(s) {
                    list.insert(i, s.clone());
                }
            }
        }
    }
    let on = !list.contains(&entry);
    with(&list, &entry, on)
}

/// `list` with `name` in it (`on`) or out of it; the order kept.
pub fn with(list: &[String], name: &str, on: bool) -> Vec<String> {
    let name = name.trim().to_lowercase();
    let mut out: Vec<String> = list.iter().filter(|n| **n != name).cloned().collect();
    if on {
        match list.iter().position(|n| *n == name) {
            Some(i) => out.insert(i, name),
            None => out.push(name),
        }
    }
    out
}

/// A list as the configurator's line shows it: comma-joined.
pub fn join(list: &[String]) -> String {
    list.join(", ")
}

/// A typed line as a list: comma-separated names, trimmed, lower case, each once.
pub fn split(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in text.split(',').map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()) {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// Where `entry` stands by `order`: its place there, else its program's first place (a program
/// whose icon id is new every run), or after every listed one. A stable sort by it keeps the
/// host's order among the unlisted.
pub fn rank(order: &[String], entry: &str) -> usize {
    order
        .iter()
        .position(|n| n == entry)
        .or_else(|| order.iter().position(|n| program(n) == program(entry)))
        .unwrap_or(usize::MAX)
}

/// The order after the icon at `from` among `present` (as shown now) is moved to `to`:
/// the shown ones as they then stand, then the remembered ones not present now.
pub fn reorder(order: &[String], present: &[String], from: usize, to: usize) -> Vec<String> {
    let mut out: Vec<String> = present.to_vec();
    if from < out.len() {
        let e = out.remove(from);
        out.insert(to.min(out.len()), e);
    }
    out.extend(order.iter().filter(|n| !present.contains(n)).cloned());
    out
}

/// A `w`x`h` BGRA picture cut to its drawn part (alpha above a faint shadow) and centred in a
/// square of that part's longer side, so every icon fills the same box whatever air its
/// program left around it. An empty picture comes back as it was.
pub fn crop_square(w: u32, h: u32, px: &[u8]) -> (u32, Vec<u8>) {
    let (w, h) = (w as usize, h as usize);
    let (mut l, mut t, mut r, mut b) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if px[(y * w + x) * 4 + 3] > 24 {
                (l, t, r, b) = (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1));
            }
        }
    }
    if r <= l || (r - l == w && b - t == h && w == h) {
        return (w as u32, px.to_vec());
    }
    let side = (r - l).max(b - t);
    let (ox, oy) = ((side - (r - l)) / 2, (side - (b - t)).div_ceil(2));
    let mut out = vec![0u8; side * side * 4];
    for y in t..b {
        let from = (y * w + l) * 4;
        let to = ((y - t + oy) * side + ox) * 4;
        out[to..to + (r - l) * 4].copy_from_slice(&px[from..from + (r - l) * 4]);
    }
    (side as u32, out)
}
