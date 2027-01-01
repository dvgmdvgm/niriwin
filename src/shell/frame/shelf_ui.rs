//! **The shelf panel, as the content of a drawer** (unified-shell ticket 17): the shelf's tabs,
//! columns and cards, laid out as a [`plan`] of named controls in logical pixels and painted with
//! the frame's painter, in either layout - the look is the owner-accepted canvas
//! (`design-source/canvas/bar-drawers/`, the shelf board): 24 px tabs, 260 px columns with a
//! 28 px header, 56 px rows, 84 px media tiles, 12 px of padding under a preset and 16 under a
//! scheme. Content and behaviour are the old Slint panel's.
//!
//! The model decides when the drawer is out ([`set_view`], from its placement intent) and what a
//! press on a card means; this file draws what the model published and reports what the pointer
//! did across the seam ([`crate::shell::shelf_panel`]). The tab, the scroll and the marquee are
//! the panel's own state, never reported.

use std::sync::{Arc, Mutex, MutexGuard};

use crate::model::bar::{MediaBadge, OpensOn, ShelfCard, ShelfGroup, ShelfPanel};
use crate::model::code::Token;
use crate::model::events::{PointerPhase, ShelfSpot};
use crate::model::frame::Box2;
use crate::shell::frame::gfx::{self, Align, Face, Font};
use crate::shell::frame::paint::Ctx;
use crate::shell::frame::panels::Look;
use crate::shell::frame::Hit;
use crate::shell::shelf_panel;

/// What a press on a control asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctl {
    /// A tab: 0 *All*, 1 *Clipboard*.
    Tab(u8),
    /// A card: pressed, it may be carried out or clicked.
    Card(u64),
    Check(u64),
    /// The + on a card: a click inserts it, a press that travels carries it.
    Paste(u64),
    Remove(u64),
    Clear,
    Invert,
    Insert,
    /// A column's header or the scroll bar: the wheel over it scrolls sideways.
    Header,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Draw {
    Tab { text: String, active: bool },
    Head { group: ShelfGroup, name: String, count: usize },
    Card { card: ShelfCard, clipboard: bool, selected: bool, media: bool },
    Check { id: u64, selected: bool, selecting: bool },
    Paste { id: u64, selecting: bool },
    Remove { id: u64, media: bool },
    /// A column's empty space, which column.
    Lasso(ShelfGroup),
    /// The sideways scroll bar's thumb, as fractions of its track.
    HBar { start: f32, len: f32 },
    Empty,
    Rule,
    Text(String),
    Button { label: String, primary: bool },
}

/// One thing in the drawer: its box (logical px from the drawer's corner), the box it is cut
/// to (a column's list), its accessible name, what it asks when pressed, how it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub b: Box2,
    pub clip: Option<Box2>,
    pub name: String,
    pub hit: Option<Hit>,
    pub draw: Draw,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub w: f32,
    pub h: f32,
    pub items: Vec<Item>,
    /// How far each column scrolls, by its group.
    pub max_scroll: Scrolls,
    pub max_hscroll: f32,
}

impl Plan {
    /// Every string the drawer shows (a card's code is shown coloured, its opening apart).
    pub fn texts(&self) -> Vec<String> {
        let mut out = Vec::new();
        for i in &self.items {
            match &i.draw {
                Draw::Head { name, count, .. } => out.extend([name.clone(), count.to_string()]),
                Draw::Card { card, .. } => {
                    out.push(card.name.clone());
                    out.push(card.detail.clone());
                }
                Draw::Text(t) => out.push(t.clone()),
                Draw::Button { label, .. } => out.push(label.clone()),
                Draw::Tab { text, .. } => out.push(text.clone()),
                Draw::Empty => out.push("Drop here".into()),
                _ => {}
            }
        }
        out
    }
}

/// One number a column, by `ShelfGroup as usize`: each scrolls on its own.
type Scrolls = [f32; 6];

const COL_W: f32 = 260.0;
const COL_GAP: f32 = 8.0;
const TABS_H: f32 = 24.0;
const ROW_H: f32 = 56.0;
const ROW_PITCH: f32 = 60.0;
const TILE: f32 = 84.0;
const TILE_PITCH: f32 = 88.0;
const PER_ROW: usize = 3;
const HEAD: f32 = 36.0;
const BAR: f32 = 44.0;
const EMPTY_H: f32 = 100.0;
/// A 12 px line's width per character, until the painter has measured the line.
const CHAR_W: f32 = 6.5;

/// What the painter's measurer said of a label, logical px: (text, bold) -> width.
static WIDTHS: Mutex<Vec<(String, bool, f32)>> = Mutex::new(Vec::new());

fn text_w(text: &str, bold: bool) -> f32 {
    let w = WIDTHS.lock().unwrap_or_else(|e| e.into_inner());
    w.iter().find(|(t, b, _)| t == text && *b == bold).map_or(CHAR_W * text.chars().count() as f32, |x| x.2)
}

/// Say how wide the painter's measurer found a label (logical px).
pub fn measured(text: &str, bold: bool, width: f32) {
    let mut w = WIDTHS.lock().unwrap_or_else(|e| e.into_inner());
    match w.iter_mut().find(|(t, b, _)| t == text && *b == bold) {
        Some(x) => x.2 = width,
        None => w.push((text.into(), bold, width)),
    }
}

struct State {
    view: Option<ShelfPanel>,
    open: bool,
    tab: u8,
    scroll: Scrolls,
    hscroll: f32,
    /// The monitor's size, logical px: the drawer is never higher than 60 % of it.
    work: (f32, f32),
    /// The card that just arrived, and when: an accent wash that fades out.
    flash: Option<(u64, f64)>,
    last_new: Option<u64>,
    press: Option<(f32, f32)>,
    /// A marquee: its corners in the drawer's logical px, and whether it travelled.
    lasso: Option<(f32, f32, f32, f32, bool, ShelfGroup)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    view: None,
    open: false,
    tab: 0,
    scroll: [0.0; 6],
    hscroll: 0.0,
    work: (1920.0, 1080.0),
    flash: None,
    last_new: None,
    press: None,
    lasso: None,
});

/// A thumbnail the shell made: the card, its size, premultiplied BGRA.
static THUMBS: Mutex<Vec<(u64, u32, u32, Arc<Vec<u8>>)>> = Mutex::new(Vec::new());

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The model's view, whole; `None` when the panel went down (what it showed stays, for the
/// drawer's slide back in).
pub fn set_view(view: Option<ShelfPanel>) {
    let mut s = lock();
    match view {
        Some(v) => {
            if !s.open {
                s.tab = (v.opens_on == OpensOn::Clipboard) as u8;
                s.scroll = [0.0; 6];
                s.hscroll = 0.0;
                s.lasso = None;
            }
            // Once per arrival: a republished view must not flash the same card again.
            if let Some(n) = v.new.filter(|n| s.last_new != Some(*n)) {
                s.flash = Some((n, super::now_ms()));
                s.last_new = Some(n);
            }
            let mut thumbs = THUMBS.lock().unwrap_or_else(|e| e.into_inner());
            thumbs.retain(|t| v.cards.iter().chain(&v.clipboard).any(|c| c.id == t.0));
            s.view = Some(v);
            s.open = true;
        }
        None => s.open = false,
    }
}

pub fn is_open() -> bool {
    lock().open
}

/// The monitor's size the drawer is capped to.
pub fn set_work(w: f32, h: f32) {
    lock().work = (w, h);
}

/// A thumbnail that arrived after the card was shown; a card that is gone ignores it.
pub fn thumb(id: u64, w: u32, h: u32, rgba: &[u8]) {
    let mut bgra = Vec::with_capacity(rgba.len());
    for p in rgba.chunks_exact(4) {
        let a = p[3] as u32;
        let m = |c: u8| (c as u32 * a / 255) as u8;
        bgra.extend([m(p[2]), m(p[1]), m(p[0]), p[3]]);
    }
    let mut thumbs = THUMBS.lock().unwrap_or_else(|e| e.into_inner());
    thumbs.retain(|t| t.0 != id);
    thumbs.push((id, w, h, Arc::new(bgra)));
}

/// Whether the flash on a new card still fades (the render loop stays awake for it).
pub fn flashing(now: f64) -> bool {
    lock().flash.is_some_and(|(_, at)| now - at < FLASH_MS)
}

const FLASH_MS: f64 = 700.0;

/// The ids of the cards the selected tab shows, in view order.
fn shown_ids(s: &State) -> Vec<u64> {
    let Some(v) = &s.view else { return Vec::new() };
    let cards = if s.tab == 1 && !v.clipboard.is_empty() { &v.clipboard } else { &v.cards };
    cards.iter().map(|c| c.id).collect()
}

// ------------------------------------------------------------------------------- the plan

/// The drawer's plan.
pub fn plan() -> Plan {
    let s = lock();
    build(s.view.as_ref(), s.tab, (s.scroll, s.hscroll), s.work)
}

/// The drawer's size (logical px).
pub fn size() -> (f32, f32) {
    let p = plan();
    (p.w, p.h)
}

fn name_of(c: &ShelfCard) -> String {
    c.name.clone()
}

fn build(view: Option<&ShelfPanel>, tab: u8, (scroll, hscroll): (Scrolls, f32), work: (f32, f32)) -> Plan {
    let Some(v) = view else { return Plan { w: 0.0, h: 0.0, items: Vec::new(), max_scroll: [0.0; 6], max_hscroll: 0.0 } };
    let pad = 12.0;
    let clipboard = tab == 1 && !v.clipboard.is_empty();
    let shown = if clipboard { &v.clipboard } else { &v.cards };
    let order = [ShelfGroup::Text, ShelfGroup::Code, ShelfGroup::Links, ShelfGroup::Files, ShelfGroup::Media, ShelfGroup::Colors];
    let cols: Vec<(ShelfGroup, Vec<&ShelfCard>)> = order
        .into_iter()
        .map(|g| (g, shown.iter().filter(|c| c.group == g).collect::<Vec<_>>()))
        .filter(|(_, cs)| !cs.is_empty())
        .collect();
    let height_of = |g: ShelfGroup, n: usize| {
        if g == ShelfGroup::Media {
            n.div_ceil(PER_ROW) as f32 * TILE_PITCH - (TILE_PITCH - TILE)
        } else {
            n as f32 * ROW_PITCH - (ROW_PITCH - ROW_H)
        }
    };
    let tallest = cols.iter().map(|(g, cs)| height_of(*g, cs.len())).fold(0.0, f32::max);
    let n = cols.len().max(1) as f32;
    let selected = &v.selected;
    let sel_count = selected.iter().filter(|id| v.cards.iter().chain(&v.clipboard).any(|c| c.id == **id)).count();
    let bar = if sel_count > 0 { BAR } else { 0.0 };
    let top = pad + TABS_H + 12.0;
    let content_w = n * COL_W + (n - 1.0) * COL_GAP;
    let w = (content_w + 2.0 * pad).min(work.0.max(2.0 * pad + 100.0));
    let view_w = w - 2.0 * pad;
    // Wider than the drawer: the columns scroll sideways, under a bar.
    let hbar = if !shown.is_empty() && content_w > view_w + 0.5 { 14.0 } else { 0.0 };
    let max_h = (content_w - view_w).max(0.0);
    let hs = hscroll.clamp(0.0, max_h);
    let list_room = (0.6 * work.1 - top - HEAD - pad - bar).max(0.0);
    let list_h = tallest.min(list_room);
    let h = if shown.is_empty() { top + EMPTY_H + pad + bar } else { top + HEAD + list_h + pad + hbar + bar };
    let mut max_scroll = [0.0; 6];
    for (g, cs) in &cols {
        max_scroll[*g as usize] = (height_of(*g, cs.len()) - list_h).max(0.0);
    }
    let mut items: Vec<Item> = Vec::new();
    let mut put = |b: Box2, clip: Option<Box2>, name: &str, hit: Option<Hit>, draw: Draw| items.push(Item { b, clip, name: name.into(), hit, draw });

    // The tabs.
    let mut x = pad;
    let mut tabs = vec![(0u8, format!("All {}", v.cards.len()))];
    if !v.clipboard.is_empty() {
        tabs.push((1, format!("Clipboard {}", v.clipboard.len())));
    }
    for (i, text) in tabs {
        let tw = 20.0 + text_w(&text, false);
        put(Box2::new(x, pad, x + tw, pad + TABS_H), None, &text.clone(), Some(Hit::Shelf(Ctl::Tab(i))), Draw::Tab { text, active: (i == 1) == clipboard });
        x += tw + 6.0;
    }

    if shown.is_empty() {
        put(Box2::new(pad, top, w - pad, top + EMPTY_H), None, "", None, Draw::Empty);
    }
    for (ci, (group, cs)) in cols.iter().enumerate() {
        let scroll = scroll[*group as usize].clamp(0.0, max_scroll[*group as usize]);
        let x0 = pad + ci as f32 * (COL_W + COL_GAP) - hs;
        let sight = Box2::new(pad, top, w - pad, top + HEAD + list_h);
        put(Box2::new(x0, top, x0 + COL_W, top + 28.0), Some(sight), "", Some(Hit::Shelf(Ctl::Header)), Draw::Head { group: *group, name: group_name(*group).into(), count: cs.len() });
        let list = Box2::new(x0, top + HEAD, x0 + COL_W, top + HEAD + list_h);
        // Behind the cards: a press on the column's empty space.
        let seen = list.intersect(&sight);
        put(list, Some(seen), "", Some(Hit::Lasso(Box2::default(), 1.0)), Draw::Lasso(*group));
        for (i, c) in cs.iter().enumerate() {
            let media = *group == ShelfGroup::Media;
            let b = if media {
                let (cx, cy) = ((i % PER_ROW) as f32 * TILE_PITCH, (i / PER_ROW) as f32 * TILE_PITCH - scroll);
                Box2::new(x0 + cx, list.t + cy, x0 + cx + TILE, list.t + cy + TILE)
            } else {
                let cy = i as f32 * ROW_PITCH - scroll;
                Box2::new(x0, list.t + cy, x0 + COL_W, list.t + cy + ROW_H)
            };
            if b.intersect(&seen).is_empty() {
                continue;
            }
            let id = c.id;
            let sel = selected.contains(&id);
            let clip = Some(seen);
            put(b, clip, &name_of(c), Some(Hit::Shelf(Ctl::Card(id))), Draw::Card { card: (*c).clone(), clipboard, selected: sel, media });
            put(Box2::new(b.l + 4.0, b.t + 4.0, b.l + 20.0, b.t + 20.0), clip, &format!("Select {}", c.name), Some(Hit::Shelf(Ctl::Check(id))), Draw::Check { id, selected: sel, selecting: sel_count > 0 });
            let pv = if media { b } else { Box2::new(b.l + 8.0, b.t + 8.0, b.l + 44.0, b.t + 44.0) };
            let (cx, cy) = ((pv.l + pv.r) / 2.0, (pv.t + pv.b) / 2.0);
            put(Box2::new(cx - 14.0, cy - 14.0, cx + 14.0, cy + 14.0), clip, &format!("Insert {}", c.name), Some(Hit::Shelf(Ctl::Paste(id))), Draw::Paste { id, selecting: sel_count > 0 });
            let ry = if media { b.t + 4.0 } else { (b.t + b.b) / 2.0 - 10.0 };
            put(Box2::new(b.r - 26.0, ry, b.r - 6.0, ry + 20.0), clip, &format!("Remove {}", c.name), Some(Hit::Shelf(Ctl::Remove(id))), Draw::Remove { id, media });
        }
    }

    if hbar > 0.0 {
        let y = top + HEAD + list_h + 3.0;
        put(Box2::new(pad, y, w - pad, y + 8.0), None, "", Some(Hit::Shelf(Ctl::Header)), Draw::HBar { start: hs / content_w, len: view_w / content_w });
    }
    // The selection bar.
    if sel_count > 0 {
        let y = h - bar;
        put(Box2::new(pad, y, w - pad, y + 1.0), None, "", None, Draw::Rule);
        put(Box2::new(pad + 4.0, y + 8.0, pad + 140.0, y + 36.0), None, "", None, Draw::Text(format!("{sel_count} selected")));
        let mut right = w - pad;
        for (label, c, primary) in [("Insert", Ctl::Insert, true), ("Invert", Ctl::Invert, false), ("Clear", Ctl::Clear, false)] {
            let bw = 24.0 + text_w(label, primary) + if primary { 17.0 } else { 0.0 };
            put(Box2::new(right - bw, y + 8.0, right, y + 36.0), None, label, Some(Hit::Shelf(c)), Draw::Button { label: label.into(), primary });
            right -= bw + 6.0;
        }
    }
    Plan { w, h, items, max_scroll, max_hscroll: max_h }
}

fn group_name(g: ShelfGroup) -> &'static str {
    match g {
        ShelfGroup::Text => "Text",
        ShelfGroup::Code => "Code",
        ShelfGroup::Links => "Links",
        ShelfGroup::Files => "Files",
        ShelfGroup::Media => "Media",
        ShelfGroup::Colors => "Colors",
    }
}

fn group_icon(g: ShelfGroup) -> &'static str {
    match g {
        ShelfGroup::Text => "notes",
        ShelfGroup::Code => "code",
        ShelfGroup::Links => "link",
        ShelfGroup::Files => "description",
        ShelfGroup::Media => "perm_media",
        ShelfGroup::Colors => "palette",
    }
}

// ----------------------------------------------------------------------------- painting

fn dev(rest: &Box2, b: Box2, s: f32) -> Box2 {
    Box2::new(rest.l + b.l * s, rest.t + b.t * s, rest.l + b.r * s, rest.t + b.b * s)
}

/// The card a hit belongs to: a card, its checkbox, its + and its ×.
fn card_of(h: &Hit) -> Option<u64> {
    match h {
        Hit::Shelf(Ctl::Card(i) | Ctl::Check(i) | Ctl::Paste(i) | Ctl::Remove(i)) => Some(*i),
        _ => None,
    }
}

/// Whether an item takes a press now: a card's checkbox, + and × only while they show.
fn acts(it: &Item, hov: Option<u64>) -> bool {
    match it.draw {
        Draw::Check { id, selected, selecting } => hov == Some(id) || selecting || selected,
        Draw::Paste { id, selecting } => hov == Some(id) && !selecting,
        Draw::Remove { id, .. } => hov == Some(id),
        _ => true,
    }
}

/// Paint the drawer whose rest place is `rest` (device px) and record its hits.
pub fn paint(ctx: &mut Ctx, rest: Box2, look: &Look) {
    let (flash, lasso) = {
        let s = lock();
        (s.flash, s.lasso)
    };
    // Pills and buttons are as wide as the measurer says their words are.
    for it in &plan().items {
        let (text, bold) = match &it.draw {
            Draw::Tab { text, .. } => (text, false),
            Draw::Button { label, primary } => (label, *primary),
            _ => continue,
        };
        let (w, _) = gfx::measure(ctx.kit, text, font(ctx, Face::Sans, 12.0, if bold { 600 } else { 400 }));
        measured(text, bold, w / ctx.s);
    }
    let p = plan();
    let s = ctx.s;
    let hov = ctx.hover.as_ref().and_then(card_of);
    for it in &p.items {
        if !acts(it, hov) {
            continue;
        }
        let b = dev(&rest, it.b, s);
        let clip = it.clip.map(|c| dev(&rest, c, s));
        let one = |ctx: &Ctx| draw(ctx, look, it, b, hov, flash);
        match clip {
            Some(c) => gfx::clip(ctx.kit, c, || one(ctx)),
            None => one(ctx),
        }
        let Some(hit) = it.hit.clone() else { continue };
        let hit = if let Hit::Lasso(..) = hit { Hit::Lasso(rest, s) } else { hit };
        let hb = clip.map_or(b, |c| b.intersect(&c));
        if !hb.is_empty() {
            ctx.hit(hb, hit);
        }
    }
    if let Some((x0, y0, x1, y1, true, _)) = lasso {
        let m = dev(&rest, Box2::new(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)), s);
        gfx::fill_rrect(ctx.kit, m, 2.0 * s, look.c.accent, 0.15);
        gfx::stroke_rrect(ctx.kit, m, 2.0 * s, s, look.c.accent, 1.0);
    }
}

fn font(ctx: &Ctx, face: Face, px: f32, weight: u16) -> Font {
    Font::new(face, px * ctx.s, weight)
}

const ALARM: u32 = 0xE5484D;

fn draw(ctx: &Ctx, look: &Look, it: &Item, b: Box2, hov: Option<u64>, flash: Option<(u64, f64)>) {
    let (k, s, c) = (ctx.kit, ctx.s, look.c);
    let tone = |base: u32| gfx::mix(base, c.foreground, 0.1);
    let centre = ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0);
    match &it.draw {
        Draw::Tab { text, active } => {
            let hovered = ctx.hover.as_ref() == it.hit.as_ref();
            gfx::fill_rrect(k, b, 12.0 * s, if *active { c.accent } else if hovered { tone(c.surface) } else { c.surface }, 1.0);
            gfx::text(k, text, b, font(ctx, Face::Sans, 12.0, 400), Align::Center, if *active { c.on_accent } else { c.foreground }, 1.0);
        }
        Draw::Head { group, name, count } => {
            gfx::icon(k, group_icon(*group), b.l + 15.0 * s, b.t + 14.0 * s, 12.0 * s, c.muted, 1.0);
            let f = font(ctx, Face::Sans, 12.0, 600);
            let (nw, _) = gfx::measure(k, name, f);
            let row = Box2::new(b.l + 28.0 * s, b.t, b.r, b.b - 4.0 * s);
            gfx::text(k, name, row, f, Align::Start, c.foreground, 1.0);
            gfx::text(k, &count.to_string(), Box2::new(row.l + nw + 6.0 * s, row.t, row.r, row.b), font(ctx, Face::Sans, 12.0, 400), Align::Start, c.muted, 1.0);
            gfx::fill_rrect(k, Box2::new(b.l, b.b - s, b.r, b.b), 0.0, c.stroke, 1.0);
        }
        Draw::Card { card, selected, media, .. } => draw_card(ctx, look, card, b, *selected, *media, hov == Some(card.id), flash),
        Draw::Check { selected, .. } => {
            if *selected {
                gfx::fill_rrect(k, b, 4.0 * s, c.accent, 1.0);
                gfx::icon(k, "check", centre.0, centre.1, 10.0 * s, c.on_accent, 1.0);
            } else {
                let h = ctx.hover.as_ref() == it.hit.as_ref();
                gfx::fill_rrect(k, b, 4.0 * s, c.background, if h { 0.95 } else { 0.7 });
                gfx::stroke_rrect(k, b, 4.0 * s, 1.5 * s, if h { c.accent } else { c.foreground }, if h { 1.0 } else { 0.8 });
            }
        }
        Draw::Paste { .. } => {
            let h = ctx.hover.as_ref() == it.hit.as_ref();
            gfx::fill_circle(k, centre.0, centre.1 + s, 14.0 * s, 0x000000, 0.25);
            gfx::fill_circle(k, centre.0, centre.1, 14.0 * s, if h { tone(c.accent) } else { c.accent }, 1.0);
            gfx::icon(k, "add", centre.0, centre.1, 12.0 * s, c.on_accent, 1.0);
        }
        Draw::Remove { .. } => {
            let h = ctx.hover.as_ref() == it.hit.as_ref();
            gfx::fill_circle(k, centre.0, centre.1, 10.0 * s, if h { ALARM } else { c.background }, if h { 1.0 } else { 0.85 });
            gfx::icon(k, "close", centre.0, centre.1, 9.0 * s, if h { 0xFFFFFF } else { c.foreground }, 1.0);
        }
        Draw::Lasso(_) => {}
        Draw::HBar { start, len } => {
            gfx::fill_rrect(k, b, 4.0 * s, c.surface, 1.0);
            let t = Box2::new(b.l + b.w() * start, b.t, b.l + b.w() * (start + len), b.b);
            gfx::fill_rrect(k, t, 4.0 * s, c.muted, 1.0);
        }
        Draw::Empty => {
            gfx::icon(k, "download", centre.0, centre.1 - 14.0 * s, 20.0 * s, c.muted, 1.0);
            gfx::text(k, "Drop here", Box2::new(b.l, centre.1 + 4.0 * s, b.r, centre.1 + 26.0 * s), font(ctx, Face::Sans, 13.0, 400), Align::Center, c.muted, 1.0);
        }
        Draw::Rule => gfx::fill_rrect(k, b, 0.0, c.stroke, 1.0),
        Draw::Text(t) => gfx::text(k, t, b, font(ctx, Face::Sans, 12.0, 400), Align::Start, c.muted, 1.0),
        Draw::Button { label, primary } => {
            let h = ctx.hover.as_ref() == it.hit.as_ref();
            let bg = if *primary { if h { tone(c.accent) } else { c.accent } } else if h { tone(c.surface) } else { c.surface };
            gfx::fill_rrect(k, b, 14.0 * s, bg, 1.0);
            let ink = if *primary { c.on_accent } else { c.foreground };
            let f = font(ctx, Face::Sans, 12.0, if *primary { 600 } else { 400 });
            if *primary {
                gfx::icon(k, "add", b.l + 16.0 * s, centre.1, 10.0 * s, ink, 1.0);
                gfx::text(k, label, Box2::new(b.l + 26.0 * s, b.t, b.r - 8.0 * s, b.b), f, Align::Start, ink, 1.0);
            } else {
                gfx::text(k, label, b, f, Align::Center, ink, 1.0);
            }
        }
    }
}

fn draw_card(ctx: &Ctx, look: &Look, card: &ShelfCard, b: Box2, selected: bool, media: bool, hovered: bool, flash: Option<(u64, f64)>) {
    let (k, s, c) = (ctx.kit, ctx.s, look.c);
    let r = 8.0 * s;
    let bg = if selected {
        gfx::mix(c.surface, c.accent, 0.16)
    } else if hovered {
        gfx::mix(c.surface, c.foreground, 0.1)
    } else {
        c.surface
    };
    gfx::fill_rrect(k, b, r, bg, 1.0);
    if let Some((id, at)) = flash.filter(|(id, _)| *id == card.id) {
        let _ = id;
        let t = ((ctx.now - at) / FLASH_MS).clamp(0.0, 1.0) as f32;
        gfx::fill_rrect(k, b, r, c.accent, 0.55 * (1.0 - t));
    }
    let (w, col) = if selected { (2.0, c.accent) } else if hovered { (1.0, c.accent) } else { (1.0, c.stroke) };
    gfx::stroke_rrect(k, b, r, w * s, col, 1.0);
    // What the card shows of its item: its thumbnail, a colour, or its group's glyph.
    let pv = if media { b } else { Box2::new(b.l + 8.0 * s, b.t + 8.0 * s, b.l + 44.0 * s, b.t + 44.0 * s) };
    let pr = if media { r } else { 4.0 * s };
    gfx::clip_rrect(k, pv, pr, || {
        gfx::fill_rrect(k, pv, 0.0, c.stroke, 1.0);
        let thumb = THUMBS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|t| t.0 == card.id).cloned();
        if let Some(sw) = card.swatch {
            // An alpha colour reads over an 8 px checkerboard.
            let cell = 8.0 * s;
            let (nx, ny) = ((pv.w() / cell).ceil() as i32, (pv.h() / cell).ceil() as i32);
            for y in 0..ny {
                for x in 0..nx {
                    let ink = if (x + y) % 2 == 0 { 0xFFFFFF } else { 0xC8C8C8 };
                    gfx::fill_rrect(k, Box2::new(pv.l + x as f32 * cell, pv.t + y as f32 * cell, pv.l + (x + 1) as f32 * cell, pv.t + (y + 1) as f32 * cell), 0.0, ink, 1.0);
                }
            }
            gfx::fill_rrect(k, pv, 0.0, (sw[0] as u32) << 16 | (sw[1] as u32) << 8 | sw[2] as u32, sw[3] as f32 / 255.0);
        } else if let Some((_, tw, th, px)) = thumb {
            let f = (pv.w() / tw as f32).min(pv.h() / th as f32);
            let (iw, ih) = (tw as f32 * f, th as f32 * f);
            let dest = Box2::new(pv.l + (pv.w() - iw) / 2.0, pv.t + (pv.h() - ih) / 2.0, pv.l + (pv.w() + iw) / 2.0, pv.t + (pv.h() + ih) / 2.0);
            gfx::image(k, &format!("shelf-{}", card.id), tw, th, &px, dest, 1.0, None);
        } else {
            gfx::icon(k, group_icon(card.group), (pv.l + pv.r) / 2.0, (pv.t + pv.b) / 2.0, if media { 20.0 } else { 14.0 } * s, c.muted, 1.0);
        }
        if hovered {
            gfx::fill_rrect(k, pv, 0.0, 0x000000, 0.45);
        }
    });
    if media {
        if card.badge != MediaBadge::None {
            let (cx, cy) = (b.r - 14.0 * s, b.b - 14.0 * s);
            gfx::fill_circle(k, cx, cy, 10.0 * s, 0x000000, 0.6);
            let g = if card.badge == MediaBadge::Video { "\u{25B6}" } else { "\u{266A}" };
            gfx::text(k, g, Box2::new(cx - 10.0 * s, cy - 10.0 * s, cx + 10.0 * s, cy + 10.0 * s), font(ctx, Face::Sans, 10.0, 400), Align::Center, 0xFFFFFF, 1.0);
        }
        return;
    }
    let words = Box2::new(b.l + 52.0 * s, b.t, b.r - 30.0 * s, b.b);
    match card.group {
        ShelfGroup::Colors => gfx::text(k, &card.name, words, font(ctx, Face::Mono, 12.0, 400), Align::Start, c.foreground, 1.0),
        ShelfGroup::Code => code(ctx, look, card, Box2::new(words.l, b.t + 8.0 * s, words.r, b.t + 40.0 * s)),
        _ => {
            gfx::text(k, &card.name, Box2::new(words.l, b.t + 10.0 * s, words.r, b.t + 28.0 * s), font(ctx, Face::Sans, 12.0, 400), Align::Start, c.foreground, 1.0);
            gfx::text(k, &card.detail, Box2::new(words.l, b.t + 30.0 * s, words.r, b.t + 48.0 * s), font(ctx, Face::Sans, 12.0, 400), Align::Start, c.muted, 1.0);
        }
    }
}

/// A code card's opening in two lines, each token in the canvas's colour (comments dimmer).
fn code(ctx: &Ctx, look: &Look, card: &ShelfCard, area: Box2) {
    let (k, s) = (ctx.kit, ctx.s);
    let luma = |c: u32| 3 * (c >> 16 & 255) + 6 * (c >> 8 & 255) + (c & 255);
    let dark = luma(look.c.foreground) > luma(look.c.background);
    let (kw, st, num, com) = if dark { (0xc792ea, 0x9ccc65, 0xf09a5c, 0x949393) } else { (0x8a3fb8, 0x3a7010, 0xa64a0b, 0x8b999b) };
    let f = font(ctx, Face::Mono, 11.5, 400);
    let spans = if card.code.is_empty() {
        vec![crate::model::code::CodeSpan { kind: Token::Plain, text: card.preview.clone() }]
    } else {
        card.code.clone()
    };
    let line_h = 15.0 * s;
    let (mut x, mut line) = (area.l, 0.0f32);
    'spans: for sp in &spans {
        let ink = match sp.kind {
            Token::Keyword => kw,
            Token::Str => st,
            Token::Number => num,
            Token::Comment => com,
            Token::Punctuation | Token::Plain => look.c.foreground,
        };
        let flat: String = sp.text.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
        for seg in flat.split_inclusive(' ') {
            let (w, _) = gfx::measure(k, seg, f);
            if x + w > area.r && x > area.l {
                line += 1.0;
                x = area.l;
                if line >= 2.0 {
                    break 'spans;
                }
            }
            let y = area.t + line * line_h;
            gfx::text(k, seg, Box2::new(x, y, (x + w + 2.0 * s).min(area.r), y + line_h), f, Align::Start, ink, 1.0);
            x += w;
        }
    }
}

// ------------------------------------------------------------------------------ clicks

fn click_spot(spot: ShelfSpot) {
    shelf_panel::emit(PointerPhase::Down, spot);
    shelf_panel::emit(PointerPhase::Up, spot);
}

/// The selection the user asked for, shown at once and reported whole; the model's next view
/// confirms it.
fn ask(ids: Vec<u64>) {
    if let Some(v) = lock().view.as_mut() {
        v.selected = ids.clone();
    }
    shelf_panel::report(ids);
}

/// The selected cards' ids, in the order they were chosen.
pub fn selected() -> Vec<u64> {
    lock().view.as_ref().map(|v| v.selected.clone()).unwrap_or_default()
}

/// A click on a control (or a button's release): what the old panel's callbacks did.
pub fn click(c: Ctl) {
    match c {
        Ctl::Tab(i) => {
            let mut s = lock();
            s.tab = i;
            s.scroll = [0.0; 6];
        }
        Ctl::Check(id) => {
            let mut ids = selected();
            match ids.iter().position(|&i| i == id) {
                Some(at) => drop(ids.remove(at)),
                None => ids.push(id),
            }
            ask(ids);
        }
        Ctl::Clear => ask(Vec::new()),
        // Over the whole tab shown; what other tabs hold stays as it is.
        Ctl::Invert => {
            let (shown, all, sel) = {
                let s = lock();
                let all: Vec<u64> = s.view.iter().flat_map(|v| v.cards.iter().chain(&v.clipboard)).map(|c| c.id).collect();
                (shown_ids(&s), all, s.view.as_ref().map(|v| v.selected.clone()).unwrap_or_default())
            };
            ask(all.into_iter().filter(|id| sel.contains(id) != shown.contains(id)).collect());
        }
        Ctl::Remove(id) => click_spot(ShelfSpot::Remove(id)),
        Ctl::Paste(id) => click_spot(ShelfSpot::Paste(id)),
        Ctl::Insert => click_spot(ShelfSpot::PasteSelected),
        Ctl::Card(_) | Ctl::Header => {}
    }
    crate::shell::frame::repaint_all();
}

/// A press on a card or its +: the card's, whose moves may carry it out.
pub fn press(c: Ctl, x: f32, y: f32) {
    lock().press = Some((x, y));
    if let Ctl::Card(id) | Ctl::Paste(id) = c {
        shelf_panel::emit(PointerPhase::Down, ShelfSpot::Card(id));
    }
}

pub fn moved(c: Ctl) {
    if let Ctl::Card(id) | Ctl::Paste(id) = c {
        shelf_panel::emit(PointerPhase::Moved, ShelfSpot::Card(id));
    }
}

/// The release of a press [`press`] began. A + that was not carried anywhere is a click.
pub fn release(c: Ctl, x: f32, y: f32) {
    let from = lock().press.take();
    match c {
        Ctl::Card(id) => shelf_panel::emit(PointerPhase::Up, ShelfSpot::Card(id)),
        Ctl::Paste(id) => {
            if from.is_some_and(|(fx, fy)| (x - fx).hypot(y - fy) > 4.0) {
                shelf_panel::emit(PointerPhase::Up, ShelfSpot::Card(id));
            } else {
                click_spot(ShelfSpot::Paste(id));
            }
        }
        _ => {}
    }
}

/// The column whose list is seen at (`x`, `y`) in the drawer's logical px.
fn column_at(p: &Plan, x: f32, y: f32) -> Option<ShelfGroup> {
    p.items.iter().find_map(|i| match i.draw {
        Draw::Lasso(g) if i.b.intersect(&i.clip.unwrap_or(i.b)).contains(x, y) => Some(g),
        _ => None,
    })
}

/// The wheel at (`x`, `y`) in the drawer's logical px: the column there scrolls up and down and
/// the others stay, or (`sideways`) all of them go left and right.
pub fn scroll(delta: i32, sideways: bool, x: f32, y: f32) {
    let p = plan();
    {
        let mut s = lock();
        let step = delta as f32 / 120.0 * 60.0;
        if sideways {
            s.hscroll = (s.hscroll - step).clamp(0.0, p.max_hscroll);
        } else if let Some(g) = column_at(&p, x, y) {
            let g = g as usize;
            s.scroll[g] = (s.scroll[g] - step).clamp(0.0, p.max_scroll[g]);
        }
    }
    crate::shell::frame::repaint_all();
}

/// A press on a column's empty space, at (`x`, `y`) in the drawer's logical px.
pub fn lasso_start(x: f32, y: f32) {
    let mut s = lock();
    let p = build(s.view.as_ref(), s.tab, (s.scroll, s.hscroll), s.work);
    s.lasso = column_at(&p, x, y).map(|g| (x, y, x, y, false, g));
}

/// The press moved: travelled, it is a marquee, and the cards it touches replace the tab's
/// selection (other tabs keep theirs) as it is drawn.
pub fn lasso_move(x: f32, y: f32) {
    let ids = {
        let mut s = lock();
        let Some((x0, y0, _, _, roped, g)) = s.lasso else { return };
        let roped = roped || (x - x0).abs() > 4.0 || (y - y0).abs() > 4.0;
        s.lasso = Some((x0, y0, x, y, roped, g));
        roped.then(|| under_marquee(&s, (x0, y0, x, y), g))
    };
    if let Some(ids) = ids {
        if let Some(v) = lock().view.as_mut() {
            v.selected = ids;
        }
        crate::shell::frame::repaint_all();
    }
}

/// The release: a marquee reports its selection, a plain click on empty space clears it.
pub fn lasso_end() {
    let (roped, any) = {
        let mut s = lock();
        let roped = s.lasso.take().is_some_and(|l| l.4);
        (roped, s.view.as_ref().is_some_and(|v| !v.selected.is_empty()))
    };
    if roped {
        shelf_panel::report(selected());
    } else if any {
        ask(Vec::new());
    }
    crate::shell::frame::repaint_all();
}

/// The cards of column `group` a marquee touches; a marquee never leaves the column it began in.
fn under_marquee(s: &State, (x0, y0, x1, y1): (f32, f32, f32, f32), group: ShelfGroup) -> Vec<u64> {
    let Some(v) = &s.view else { return Vec::new() };
    let m = Box2::new(x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1));
    let p = build(Some(v), s.tab, (s.scroll, s.hscroll), s.work);
    let hit: Vec<u64> = p
        .items
        .iter()
        .filter_map(|i| match (&i.draw, &i.hit) {
            (Draw::Card { card, .. }, _) if card.group == group && !i.b.intersect(&i.clip.unwrap_or(i.b)).intersect(&m).is_empty() => Some(card.id),
            _ => None,
        })
        .collect();
    let shown = shown_ids(s);
    v.cards.iter().chain(&v.clipboard).map(|c| c.id).filter(|id| hit.contains(id) || (!shown.contains(id) && v.selected.contains(id))).collect()
}
