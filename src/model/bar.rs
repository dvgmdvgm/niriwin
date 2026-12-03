//! **The bar's snapshot**: what one monitor's top bar says, folded out of the model and
//! pushed across the seam.
//!
//! Three rules carry the file:
//!
//! * **The snapshot is pushed, never pulled.** The bar wants to know where the viewport
//!   is and what stands on every other workspace, and the obvious way to answer that is
//!   a getter on the layer state - which is a *pull* across a one-way seam. So this
//!   travels as a [`crate::model::intents::PlacementIntent`], by the same channel as the
//!   overlay hints, and the named core debt the map collected for it is dissolved rather
//!   than paid.
//! * **The bar shows columns, not windows** (CONTEXT.md, *Top bar*). A column with more
//!   than one window is **one** thing on the bar with a count on it, never several - and
//!   counting is licensed here and nowhere else in the model.
//! * **A column's display mode is not on the bar.** Tabbed and normal read identically
//!   there, which is why nothing in this file has a word for the mode: it is not
//!   filtered out downstream, it never enters.
//!
//! Everything below is a pure fold - workspaces and executables in, pills out - so it is
//! tested by being called, not through the seam. The seam's job is that the right fold
//! reaches the right monitor, and that is `tests/bar_snapshot.rs`'s other half.

use crate::model::config::{ContentDrag, ShelfButton};
use crate::model::events::ZoneSpot;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::Motion;

/// A window's executable, as identity reported it. `None` is *could not be read*, and
/// it is not the same as another program: two unreadable windows are the same unknown
/// program here, because the bar has exactly one picture for both.
pub type Exe = Option<String>;

/// **Five**, and it means two different things that are the same number by accident of
/// the eye rather than by arithmetic: how many columns an inactive pill shows, and how
/// many dots a column may carry. Past five, counting by eye stops working.
pub const FIVE: usize = 5;

/// How many icons fit inside a frame before the frame stops being readable. Past it the
/// group shows one fewer and says how many it left out.
const FRAMED: usize = 4;

/// One column of a workspace, as one thing on the bar. The two forms are the whole of
/// what a column can look like, and the choice between them is **by executable**: a
/// class lies about Chromium-shaped programs, and an icon is a picture rather than a
/// quantity.
///
/// Both forms carry `window`, the column's **focused** window - what a click on the icon
/// lands on. It is a name and not a position: the bar is a picture of a moment, and by
/// the time a finger comes down the strip may have been rearranged, so an index would
/// address whatever moved into the slot instead.
#[derive(Clone, Debug, PartialEq)]
pub enum Pip {
    /// Every window of the column runs the same program: **one icon, and up to five
    /// dots**. The fifth dot means "five or more" - it is a picture of a count, not the
    /// count itself. A column of one window carries no dots at all: one dot under every
    /// lone column would be a mark that never varies, and a mark that never varies says
    /// nothing.
    Same {
        exe: Exe,
        dots: usize,
        window: WindowId,
    },
    /// The column holds different programs: **a framed group**, up to four icons. Past
    /// four it is the first three and the number it left out, because a fifth icon in a
    /// frame is narrower than it is legible.
    Mixed {
        exes: Vec<Exe>,
        more: usize,
        window: WindowId,
    },
}

/// One workspace on the bar: its label, whether the viewport is on it, and its columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Pill {
    /// The workspace's **1-based number** on this monitor, and after it the name config
    /// gave it, if any - `3 · web` (`settings::slot_label`). Never empty: a pill of icons
    /// alone would leave a named empty workspace mute, and "jump to the seventh" blind;
    /// the number stays in front of a name so the name never hides the digit that
    /// reaches it.
    pub label: String,
    pub active: bool,
    /// The columns standing in the workspace, in strip order. The **active** workspace
    /// shows all of them - that is an invariant of the picture, not a preference - and
    /// an inactive one shows the first five.
    pub columns: Vec<Pip>,
    /// The pill was **cut**, and the cut is drawn as a gradient fade over its last few
    /// pixels rather than as a "+n". There are already dots and frames in the same row;
    /// a third counter there is a row the eye stops reading.
    pub faded: bool,
}

/// What a transition zone is doing. `Held`: the load is over it and its hold runs (set by the
/// hold clock in `Layout`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneState {
    Idle,
    Held,
    Refused,
}

/// One transition zone of a content drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone {
    pub spot: ZoneSpot,
    pub state: ZoneState,
    /// Items on the shelf; non-zero only on the *Shelf* zone.
    pub count: usize,
}

/// Which group a card files under. Declared in column order: left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ShelfGroup {
    Text,
    Code,
    Links,
    Files,
    Media,
    Colors,
}

/// What a Media card's tile is badged with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaBadge {
    None,
    Video,
    Audio,
}

/// The bar's Shelf button: where it sits and how many items it counts (0 draws the icon alone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShelfView {
    pub at: ShelfButton,
    pub count: usize,
}

/// One card of the shelf panel: the item's id, its group, the name under the preview, a short
/// detail line, and what the preview is made from (the first file's path, a text's opening,
/// a link's address).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShelfCard {
    pub id: u64,
    pub group: ShelfGroup,
    pub name: String,
    pub detail: String,
    pub preview: String,
    /// A Media card's ▶ or ♪, from its first file's extension.
    pub badge: MediaBadge,
    /// A Code card: the colouring spans of the preview opening; empty for every other card.
    pub code: Vec<crate::model::code::CodeSpan>,
    /// A Colors card: the value's sRGB swatch and alpha (u8 each, so the card stays `Eq`).
    pub swatch: Option<[u8; 4]>,
}

/// Why the panel is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelOpen {
    /// A click on the bar's shelf count.
    Click,
    /// A load held over the *Shelf* zone (the panel opens by itself).
    Held,
}

/// What the panel hangs from: the Shelf button on the bar, or the Shelf zone of a drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelAnchor {
    Button,
    Zone,
}

/// The panel's left edge: centred on the anchor's x, kept inside `[left, right]`; when it is
/// wider than that, the left edge wins.
pub fn panel_left(anchor_x: i32, width: i32, left: i32, right: i32) -> i32 {
    (anchor_x - width / 2).min(right - width).max(left)
}

/// **The shelf panel view**, whole: standing under `monitor`'s bar, cards newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShelfPanel {
    pub monitor: crate::model::ids::MonitorId,
    pub why: PanelOpen,
    pub anchor: PanelAnchor,
    pub cards: Vec<ShelfCard>,
    /// The clipboard history, newest first, built by the same card function (a single URL reads as
    /// Links, like a dropped one). Ids never collide with the shelf's.
    pub clipboard: Vec<ShelfCard>,
    /// The tab the panel lands on each time it opens.
    pub opens_on: OpensOn,
    /// The card that just arrived by a drop, for the accent flash.
    pub new: Option<u64>,
    /// The selected cards' ids, in view order (shelf newest first, then the history).
    pub selected: Vec<u64>,
}

/// The tab a freshly opened panel shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpensOn {
    All,
    /// The shelf is empty and the clipboard history is not.
    Clipboard,
}

const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "bmp", "webp", "tif", "tiff", "heic", "ico", "svg"];
const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "mov", "avi", "webm", "wmv", "m4v"];
const AUDIO_EXTENSIONS: &[&str] = &["mp3", "wav", "flac", "ogg", "m4a", "aac", "opus", "wma"];

/// The opening of a file as a card shows it, from the file's first bytes: a UTF-8 or UTF-16
/// byte order mark is honoured, otherwise UTF-8. `None` for binary (a NUL byte) or invalid text;
/// a sample cut mid-character is fine.
pub fn decode_text_sample(bytes: &[u8]) -> Option<String> {
    let utf16 = |b: &[u8], unit: fn([u8; 2]) -> u16| {
        let mut units: Vec<u16> = b.chunks_exact(2).map(|c| unit([c[0], c[1]])).collect();
        if units.last().is_some_and(|u| (0xD800..0xDC00).contains(u)) {
            units.pop(); // a surrogate pair cut in half
        }
        String::from_utf16(&units).ok()
    };
    let text = match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, u16::from_le_bytes)?,
        [0xFE, 0xFF, rest @ ..] => utf16(rest, u16::from_be_bytes)?,
        _ => {
            let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
            match std::str::from_utf8(b) {
                Ok(s) => s.to_string(),
                Err(e) if e.error_len().is_none() => std::str::from_utf8(&b[..e.valid_up_to()]).ok()?.to_string(),
                Err(_) => return None,
            }
        }
    };
    (!text.contains('\0')).then(|| cut(text.trim_start(), 200))
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!("{}\u{2026}", s.chars().take(n).collect::<String>())
    } else {
        s.to_string()
    }
}

/// A link's host: no scheme, no `www.`, no port, path or query.
fn domain(link: &str) -> &str {
    let rest = link.split_once("://").map_or(link, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next().unwrap_or("");
    host.strip_prefix("www.").unwrap_or(host)
}

/// Query parameters that only say where a click came from (`utm_*` besides).
const TRACKING: [&str; 13] = [
    "fbclid", "gclid", "dclid", "gbraid", "wbraid", "msclkid", "mc_cid", "mc_eid", "igshid", "yclid", "_hsenc", "_hsmi",
    "ref_src",
];

/// A link without its tracking parameters; every other byte, and the fragment, stay as they were.
pub fn clean_link(link: &str) -> String {
    let (rest, frag) = link.split_once('#').map_or((link, None), |(r, f)| (r, Some(f)));
    let Some((base, query)) = rest.split_once('?') else { return link.to_string() };
    let tracked = |kv: &&str| {
        let name = kv.split('=').next().unwrap_or("").to_ascii_lowercase();
        name.starts_with("utm_") || TRACKING.contains(&name.as_str())
    };
    if !query.split('&').any(|kv| tracked(&kv)) {
        return link.to_string();
    }
    let kept: Vec<&str> = query.split('&').filter(|kv| !tracked(kv)).collect();
    let mut out = base.to_string();
    if !kept.is_empty() {
        out = format!("{out}?{}", kept.join("&"));
    }
    if let Some(f) = frag {
        out = format!("{out}#{f}");
    }
    out
}

/// Whether a text is exactly one http(s) URL, with a host.
fn is_url(t: &str) -> bool {
    let t = t.trim();
    let host = domain(t);
    (t.starts_with("http://") || t.starts_with("https://"))
        && !t.contains(char::is_whitespace)
        && !host.is_empty()
        && !host.contains(',')
}

/// The cleaned address of a load that is one URL, whether it came as a link or as a text.
pub fn url_of(load: &crate::model::events::LoadItem) -> Option<String> {
    use crate::model::events::LoadItem;
    match load {
        LoadItem::Link(l) => Some(clean_link(l.trim())),
        LoadItem::Text(t) if is_url(t) => Some(clean_link(t.trim())),
        _ => None,
    }
}

/// A load as it is kept: a link, or a text that is exactly one URL, is cleaned.
pub fn clean_load(load: crate::model::events::LoadItem) -> crate::model::events::LoadItem {
    use crate::model::events::LoadItem;
    match load {
        LoadItem::Link(l) => LoadItem::Link(clean_link(&l)),
        LoadItem::Text(t) if is_url(&t) => match clean_link(t.trim()) {
            cleaned if cleaned == t.trim() => LoadItem::Text(t), // nothing stripped: byte for byte
            cleaned => LoadItem::Text(cleaned),
        },
        other => other,
    }
}

/// A byte count as a person reads it: 512 B, 2 KB, 1.5 MB.
fn size(bytes: u64) -> String {
    let mut v = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB"] {
        if v < 1024.0 {
            break;
        }
        v /= 1024.0;
        unit = next;
    }
    if v.fract() < 0.05 { format!("{v:.0} {unit}") } else { format!("{v:.1} {unit}") }
}

/// The extension of a path, lower case.
fn ext(p: &std::path::Path) -> Option<String> {
    p.extension().map(|e| e.to_string_lossy().to_lowercase())
}

/// Which column a load files under, decided from values only.
pub fn group_of(load: &crate::model::events::LoadItem) -> ShelfGroup {
    use crate::model::events::LoadItem;
    match load {
        LoadItem::Files(paths, _, folder) => {
            let media = |e: &str| [IMAGE_EXTENSIONS, VIDEO_EXTENSIONS, AUDIO_EXTENSIONS].iter().any(|l| l.contains(&e));
            if !folder && !paths.is_empty() && paths.iter().all(|p| ext(p).is_some_and(|e| media(&e))) {
                ShelfGroup::Media
            } else {
                ShelfGroup::Files
            }
        }
        LoadItem::Text(t) if crate::model::colour::parse(t).is_some() => ShelfGroup::Colors,
        LoadItem::Text(t) if is_url(t) => ShelfGroup::Links,
        LoadItem::Text(t) if crate::model::code::looks_like_code(t) => ShelfGroup::Code,
        LoadItem::Text(_) => ShelfGroup::Text,
        LoadItem::Link(_) => ShelfGroup::Links,
    }
}

/// What an item reads as on its card, decided from values only.
pub fn shelf_card(id: u64, load: &crate::model::events::LoadItem) -> ShelfCard {
    use crate::model::events::LoadItem;
    let group = group_of(load);
    match load {
        LoadItem::Files(paths, bytes, folder) => {
            let detail = match paths.as_slice() {
                [_] if *folder => "Folder".into(),
                [one] => {
                    let kind = ext(one).map_or_else(|| "File".into(), |e| e.to_uppercase());
                    if *bytes == 0 { kind } else { format!("{kind} · {}", size(*bytes)) }
                }
                many => format!("{} files", many.len()),
            };
            let first = paths.first().and_then(|p| ext(p)).unwrap_or_default();
            ShelfCard {
                id,
                group,
                name: paths
                    .first()
                    .map(|p| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned())
                    .unwrap_or_default(),
                detail,
                preview: paths.first().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
                badge: match (group, first.as_str()) {
                    (ShelfGroup::Media, e) if VIDEO_EXTENSIONS.contains(&e) => MediaBadge::Video,
                    (ShelfGroup::Media, e) if AUDIO_EXTENSIONS.contains(&e) => MediaBadge::Audio,
                    _ => MediaBadge::None,
                },
                code: vec![],
                swatch: None,
            }
        }
        LoadItem::Text(t) if group == ShelfGroup::Links => shelf_card(id, &LoadItem::Link(t.trim().to_string())),
        LoadItem::Text(t) => {
            let preview = cut(t.trim_start(), 200);
            ShelfCard {
                id,
                group,
                name: cut(t.trim_start().lines().next().unwrap_or(""), 60),
                detail: format!("{} chars", t.chars().count()),
                code: if group == ShelfGroup::Code { crate::model::code::tokenize(&preview) } else { vec![] },
                preview,
                badge: MediaBadge::None,
                swatch: crate::model::colour::parse(t),
            }
        }
        LoadItem::Link(l) => ShelfCard {
            id,
            group,
            name: l.split_once("://").map_or(l.as_str(), |(_, r)| r).to_string(),
            detail: domain(l).to_string(),
            preview: l.clone(),
            badge: MediaBadge::None,
            code: vec![],
            swatch: None,
        },
    }
}

/// **The zone layout**: *Shelf*, only if its switch is on. *Shelf* is refused for a load with
/// nothing to keep.
pub fn zones(switches: &ContentDrag, shelvable: bool, shelf_count: usize) -> Vec<Zone> {
    let mut out = Vec::new();
    if switches.shelf {
        out.push(Zone {
            spot: ZoneSpot::Shelf,
            state: if shelvable { ZoneState::Idle } else { ZoneState::Refused },
            count: shelf_count,
        });
    }
    out
}

/// One monitor's whole bar content.
#[derive(Clone, Debug, PartialEq)]
pub struct BarSnapshot {
    pub monitor: MonitorId,
    pub pills: Vec<Pill>,
    /// The floating windows of the workspace this monitor is **showing**, in id order,
    /// each with the program to draw it by. Overview's rows carry no floats at all, so
    /// while overview is up this is the only place one is visible - and a float that is
    /// sunken or buried under a column is findable here and one click away.
    ///
    /// They are not pills and they are not columns: a float belongs to no column, and
    /// the workspace it belongs to is the one on screen by construction.
    pub floats: Vec<(WindowId, Exe)>,
    /// Whether this monitor's floating layer is **sunken**. It travels as a *value* in
    /// the picture rather than as a getter on the layer, which is the whole of why the
    /// core debt issue 05 collected for the bar was never owed: the seam still only
    /// pushes, and the layer still has no state readable from outside.
    pub sunken: bool,
    /// What the Tasks widget needs of the model, whole-desktop (the widget's scope picks from it).
    pub tasks: crate::model::tasks::Facts,
    /// The transition zones of an open content drag on this monitor. Non-empty means they
    /// stand **instead of** `pills`, which is then empty.
    pub zones: Vec<Zone>,
    /// The Shelf button: present whenever the shelf is on, absent when it is off.
    pub shelf: Option<ShelfView>,
    /// **The bar's kind of motion, as a field on the snapshot** (ticket `look/20`;
    /// `spec.md` §8 and §12) - verbatim as the curtain's raise already carries one, and
    /// for the same reason: guessing it by diff in the shell would be a second,
    /// independent answer to "why did the bar change", diverging from this one on day
    /// one. Always [`Motion::Workspace`] with `dy` unused (the bar has no vertical axis
    /// to sign): a pill's birth and death, a shrink by the ladder and the accent stripe's
    /// move are one update that arrives for one reason, so the whole plank moves under
    /// one tuning rather than negotiating a cause per pixel. Nothing comes back for it -
    /// nobody waits on the bar the way the model waits on the curtain's settle.
    pub motion: Motion,
}

/// **One column, folded.** Its focused window and the executables of its windows in
/// column order, in; the one thing the bar draws for it, out.
pub fn pip(window: WindowId, exes: &[Exe]) -> Pip {
    let mut distinct: Vec<Exe> = Vec::new();
    for e in exes {
        if !distinct.contains(e) {
            distinct.push(e.clone());
        }
    }
    match distinct.len() {
        // A column with no windows does not exist (CONTEXT.md) - it ceases to be rather
        // than lingering empty. Answered anyway, because a fold that panics on a case
        // the model forbids is a second place the invariant has to hold.
        0 => Pip::Same {
            exe: None,
            dots: 0,
            window,
        },
        1 => Pip::Same {
            exe: distinct.remove(0),
            // The count, clipped to what an eye can read, and nothing for a lone window.
            dots: if exes.len() > 1 { exes.len().min(FIVE) } else { 0 },
            window,
        },
        n if n <= FRAMED => Pip::Mixed {
            exes: distinct,
            more: 0,
            window,
        },
        n => Pip::Mixed {
            exes: distinct[..FRAMED - 1].to_vec(),
            more: n - (FRAMED - 1),
            window,
        },
    }
}

/// **One workspace, folded.** The label, whether the viewport is here, and the columns
/// as their focused window and their windows' executables.
pub fn pill(label: String, active: bool, columns: &[(WindowId, Vec<Exe>)]) -> Pill {
    let shown = if active {
        columns.len()
    } else {
        columns.len().min(FIVE)
    };
    Pill {
        label,
        active,
        columns: columns[..shown]
            .iter()
            .map(|(window, exes)| pip(*window, exes))
            .collect(),
        faded: shown < columns.len(),
    }
}
