//! **Widget slots**, the second half of the shell's one layout function (unified-shell spec,
//! Model → One layout function, Orientation): every widget on whichever edge it names, in its
//! zone, in the form its kind declares for the edge's orientation. Pure; the text measurer is a
//! trait so a test needs no font. Also the bar's **width ladder** and its rules, which used to
//! live in the shell: [`place_row`] is the one walk both the bar and the slots take.
//!
//! Lives beside `shell_layout.rs` (which it reads) rather than in it; the two are one function to
//! a caller.

use crate::model::bar::{Pill, FIVE};
use crate::model::bar_widgets::{Kind, Widget, Zone};
use crate::model::frame::Box2;
use crate::model::shell_config::{EdgeState, ShellSettings, Side, SIDES};
use crate::model::shell_layout::Layout;

/// What the layout needs to know about text, in device pixels.
pub trait TextMeasurer {
    /// One line of `text`, as wide as it is written.
    fn width(&self, text: &str) -> f32;
    /// A line's height.
    fn line(&self) -> f32;
    /// A glyph's square.
    fn icon(&self) -> f32;
    /// The small gap between neighbours that belong together.
    fn air(&self) -> f32;
    /// The room left at each end of an edge.
    fn pad(&self) -> f32;
    /// `(end inset, gap)` when `side` sets its own margins instead of the pad and gaps above:
    /// `(0, 0)` lays its widgets end to end, each one's length then carrying its own margins
    /// ([`Natural::Len`]).
    fn margins(&self, _side: Side) -> Option<(f32, f32)> {
        None
    }
    /// The room between two neighbours when the style fixes it; `None`: the bar's own rule.
    fn gap(&self, _a: Kind, _b: Kind) -> Option<f32> {
        None
    }
}

/// A widget kind's form on a vertical edge. Horizontal edges are always [`Form::Inline`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Inline,
    /// Short parts one above the other: pills, the clock as hours over minutes, glyphs.
    Stacked,
    /// One line of text written upward.
    Upward,
    /// The glyph alone; the text lives in the widget's panel.
    IconOnly,
}

pub fn vertical_form(kind: Kind) -> Form {
    match kind {
        Kind::FocusedTitle => Form::Upward,
        Kind::Media | Kind::Sysmon | Kind::Keyboard => Form::IconOnly,
        _ => Form::Stacked,
    }
}

/// What a widget has to show, as the shell reads it from its sources.
#[derive(Clone, Debug, PartialEq)]
pub enum Natural {
    /// `line` horizontally; `stack` (when not empty) one line each when stacked.
    Text { line: String, stack: Vec<String> },
    Icon,
    /// The workspace pills' length along the edge at each ladder step.
    Pills([f32; 4]),
    /// The floating windows' icons, `n` of them.
    Floats { n: usize },
    /// A length of its own along the edge, margins included.
    Len(f32),
    /// `n` cells of `cell` an `air` apart, the first of them to go when the row is short.
    Cells { n: usize, cell: f32, air: f32 },
}

/// Which monitor the layout is for, as a widget's filter reads it.
#[derive(Clone, Copy, Debug)]
pub struct WhichMonitor<'a> {
    pub key: &'a str,
    pub device: &'a str,
    pub primary: bool,
}

/// One widget's place: its box on the monitor, in device pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    /// The widget's index in its edge's list.
    pub index: usize,
    pub kind: Kind,
    pub side: Side,
    pub zone: Zone,
    pub form: Form,
    pub at: Box2,
    /// Of the ladder, for the pills.
    pub step: usize,
    /// How many floating icons are left after the cut.
    pub floats: usize,
    /// When the widget's panel opens.
    pub open: crate::model::bar_widgets::Open,
    /// Not empty: this is the zone's **"+N" slot** (an ordinary [`Kind::Custom`] button that opens
    /// the overflow drawer) and these are the widgets, by index in the edge's list, that did not fit
    /// and wait behind it. `index` is the first of them.
    pub more: Vec<usize>,
}

/// A widget's length along its row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Extent {
    Fixed(f32),
    /// The pills, per ladder step.
    Pills([f32; 4]),
    /// `n` icons an `air` apart: the first to go when the row is short.
    Floats { n: usize, icon: f32, air: f32 },
}

#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub zone: Zone,
    pub kind: Kind,
    pub extent: Extent,
}

/// One row along an edge. `start..end` is the free span; the centre zone centres on
/// `origin..origin + total`.
pub struct Row<'a> {
    pub origin: f32,
    pub start: f32,
    pub end: f32,
    pub total: f32,
    /// The room between two zones.
    pub zone_gap: f32,
    /// The pills' own trailing air, when they end a zone.
    pub trail: f32,
    /// The room between two neighbours in a zone.
    pub gap: &'a dyn Fn(Kind, Kind) -> f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    /// Each item's start along the row, in item order.
    pub pos: Vec<f32>,
    pub extent: Vec<f32>,
    pub step: usize,
    /// The first floats widget's icon count after the cut.
    pub floats: usize,
    /// Every item's own icon count after the cut (0 for an item that is not a row of icons).
    pub counts: Vec<usize>,
    /// Whether the row fits at some step of the ladder (else the floor was laid out overlapping).
    pub fits: bool,
}

/// **The width ladder, one step of it**: five columns, three, one, the bare number. **The
/// active pill never enters it** - its completeness is an invariant of the snapshot.
pub fn shown_columns(pill: &Pill, step: usize) -> usize {
    if pill.active {
        return pill.columns.len();
    }
    let cap = match step {
        0 => FIVE,
        1 => 3,
        2 => 1,
        _ => 0,
    };
    pill.columns.len().min(cap)
}

/// The narrow-bar rule: the middle zones keep their words only while all of them fit in the
/// free span together, gaps included; otherwise every one drops its word at once.
pub fn words_fit(widths: &[i32], gap: i32, free: i32) -> bool {
    widths.iter().sum::<i32>() + (widths.len() as i32 - 1).max(0) * gap <= free
}

fn length(e: Extent, step: usize, floats: usize) -> f32 {
    // `floats` is the item's own count.
    match e {
        Extent::Fixed(f) => f,
        Extent::Pills(p) => p[step.min(3)],
        Extent::Floats { icon, air, .. } => floats as f32 * icon + (floats as f32 - 1.0).max(0.0) * air,
    }
}

/// **One row's walk** over `items` (in zone order, then list order): the pills yield, not the
/// floats - the floats get what is left once every pill is at its bare number, and past that they
/// are cut from the front; then the pills walk the ladder down until the row fits, the bare
/// number being the floor. Then each zone's items are placed.
pub fn place_row(row: &Row, items: &[Item]) -> Placed {
    let zone_w = |z: Zone, step: usize, fl: &[usize]| -> f32 {
        let zs: Vec<(usize, &Item)> = items.iter().enumerate().filter(|(_, i)| i.zone == z).collect();
        let mut total = 0.0;
        for (n, &(at, it)) in zs.iter().enumerate() {
            total += length(it.extent, step, fl[at]);
            if let Some((_, next)) = zs.get(n + 1) {
                total += (row.gap)(it.kind, next.kind);
            } else if it.kind == Kind::Workspaces {
                total += row.trail;
            }
        }
        total
    };
    let fits = |step: usize, fl: &[usize], zgap: f32| -> bool {
        let (l, c, r) = (zone_w(Zone::Left, step, fl), zone_w(Zone::Center, step, fl), zone_w(Zone::Right, step, fl));
        let gl = if l > 0.0 { zgap } else { 0.0 };
        let gr = if r > 0.0 { zgap } else { 0.0 };
        if c == 0.0 {
            row.start + l + if l > 0.0 && r > 0.0 { zgap } else { 0.0 } + r <= row.end
        } else {
            let cl = row.origin + ((row.total - c) / 2.0).floor();
            row.start + l + gl <= cl && cl + c + gr <= row.end - r
        }
    };
    // Each row of icons has its own count; the cut takes one icon at a time from the first
    // that still has any.
    let mut counts: Vec<usize> = items.iter().map(|i| if let Extent::Floats { n, .. } = i.extent { n } else { 0 }).collect();
    while !fits(3, &counts, 0.0) {
        let Some(c) = counts.iter_mut().find(|c| **c > 0) else { break };
        *c -= 1;
    }
    let found = (0..=3).find(|&s| fits(s, &counts, row.zone_gap));
    let step = found.unwrap_or(3);

    let extent: Vec<f32> = items.iter().zip(&counts).map(|(i, &c)| length(i.extent, step, c).max(0.0)).collect();
    let mut pos = vec![0.0; items.len()];
    for z in [Zone::Left, Zone::Center, Zone::Right] {
        let idx: Vec<usize> = (0..items.len()).filter(|&i| items[i].zone == z).collect();
        if idx.is_empty() {
            continue;
        }
        let total: f32 =
            idx.iter().map(|&i| extent[i]).sum::<f32>() + idx.windows(2).map(|p| (row.gap)(items[p[0]].kind, items[p[1]].kind)).sum::<f32>();
        let mut x = match z {
            Zone::Left => row.start,
            Zone::Center => row.origin + ((row.total - total) / 2.0).floor(),
            Zone::Right => row.end - total,
        };
        for (n, &i) in idx.iter().enumerate() {
            pos[i] = x;
            x += extent[i];
            if let Some(&next) = idx.get(n + 1) {
                x += (row.gap)(items[i].kind, items[next].kind);
            }
        }
    }
    let floats = items.iter().position(|i| matches!(i.extent, Extent::Floats { .. })).map_or(0, |i| counts[i]);
    Placed { pos, extent, step, floats, counts, fits: found.is_some() }
}

/// The bar's gap rule without a style: the pills and the marks stand an air apart, the rest half
/// a line.
fn default_gap(m: &dyn TextMeasurer, a: Kind, b: Kind) -> f32 {
    let mark = |k: Kind| matches!(k, Kind::Floats | Kind::Deaf | Kind::Layer);
    if a == Kind::Workspaces || b == Kind::Workspaces || (mark(a) && mark(b)) {
        m.air()
    } else {
        (m.line() / 2.0).floor()
    }
}

/// The slot under a point, on whichever edge: a widget's inputs and bindings are the same
/// wherever it stands (`Slot::side` and `Slot::index` name it in the settings).
pub fn slot_at(slots: &[Slot], x: f32, y: f32) -> Option<&Slot> {
    slots.iter().find(|s| s.at.contains(x, y))
}

/// A widget's length along an edge and its form there.
fn along(m: &dyn TextMeasurer, kind: Kind, vertical: bool, n: &Natural) -> (Form, Extent) {
    let form = if vertical { vertical_form(kind) } else { Form::Inline };
    let extent = match (n, form) {
        (Natural::Pills(p), _) => Extent::Pills(*p),
        (Natural::Floats { n }, _) => Extent::Floats { n: *n, icon: m.icon(), air: m.air() },
        (Natural::Len(l), _) => Extent::Fixed(*l),
        (Natural::Cells { n, cell, air }, _) => Extent::Floats { n: *n, icon: *cell, air: *air },
        (Natural::Icon, _) | (Natural::Text { .. }, Form::IconOnly) => Extent::Fixed(m.icon()),
        (Natural::Text { stack, .. }, Form::Stacked) if !stack.is_empty() => {
            Extent::Fixed(stack.len() as f32 * m.line() + (stack.len() as f32 - 1.0) * m.air())
        }
        (Natural::Text { line, .. }, _) => Extent::Fixed(m.width(line)),
    };
    (form, extent)
}

/// **One edge's widget slots**: `widgets` laid along `rect` (the edge's box), in zone order, then
/// list order, honouring each widget's monitor filter; `content` says what a widget shows (and for
/// which orientation), `None` for a widget that has nothing to show here.
pub fn edge_slots(
    side: Side,
    rect: Box2,
    widgets: &[Widget],
    m: &dyn TextMeasurer,
    mon: WhichMonitor,
    content: &dyn Fn(&Widget, bool) -> Option<Natural>,
) -> Vec<Slot> {
    let vertical = matches!(side, Side::Left | Side::Right);
    let mut placed: Vec<(usize, Form, Item)> = Vec::new();
    for (index, w) in widgets.iter().enumerate() {
        if !w.enabled || !w.monitors.includes(mon.key, mon.device, mon.primary) {
            continue;
        }
        let Some(n) = content(w, vertical) else { continue };
        let (form, extent) = along(m, w.kind, vertical, &n);
        placed.push((index, form, Item { zone: w.zone, kind: w.kind, extent }));
    }
    placed.sort_by_key(|(_, _, i)| i.zone);
    let (origin, total) = if vertical { (rect.t, rect.b - rect.t) } else { (rect.l, rect.r - rect.l) };
    let own = m.margins(side);
    let gap = |a, b| own.map(|o| o.1).or_else(|| m.gap(a, b)).unwrap_or_else(|| default_gap(m, a, b));
    let pad = own.map_or(m.pad(), |o| o.0);
    let row = Row {
        origin,
        start: origin + pad,
        end: origin + total - pad,
        total,
        zone_gap: own.map_or((m.line() / 2.0).floor(), |o| o.1),
        trail: if own.is_some() { 0.0 } else { m.air() },
        gap: &gap,
    };
    // **Overflow**: while the row does not fit, the zone with the most in it gives up its last
    // widget to that zone's "+N" slot, which stands at the zone's end.
    let mut hidden: [Vec<usize>; 3] = Default::default();
    let (entries, p) = loop {
        let mut entries: Vec<(usize, Form, Item, Vec<usize>)> = Vec::new();
        for z in crate::model::bar_widgets::ZONES {
            entries.extend(placed.iter().filter(|e| e.2.zone == z).map(|(i, f, it)| (*i, *f, *it, Vec::new())));
            if let Some(&first) = hidden[z as usize].iter().min() {
                let len = (m.width(&format!("+{}", hidden[z as usize].len())) + 2.0 * m.air()).max(m.icon());
                let item = Item { zone: z, kind: Kind::Custom, extent: Extent::Fixed(len) };
                let mut more = hidden[z as usize].clone();
                more.sort_unstable();
                entries.push((first, if vertical { Form::Stacked } else { Form::Inline }, item, more));
            }
        }
        let items: Vec<Item> = entries.iter().map(|e| e.2).collect();
        let p = place_row(&row, &items);
        let len_of = |z: Zone| entries.iter().zip(&p.extent).filter(|(e, _)| e.2.zone == z).map(|(_, l)| l).sum::<f32>();
        let crowded = crate::model::bar_widgets::ZONES.into_iter().filter(|z| placed.iter().any(|e| e.2.zone == *z)).max_by(|a, b| len_of(*a).total_cmp(&len_of(*b)));
        match crowded {
            Some(z) if !p.fits => {
                let at = placed.iter().rposition(|e| e.2.zone == z).unwrap_or(0);
                hidden[z as usize].push(placed.remove(at).0);
            }
            _ => break (entries, p),
        }
    };
    let mut out = Vec::new();
    for (n, (index, form, item, more)) in entries.into_iter().enumerate() {
        let (a, b) = (p.pos[n], p.pos[n] + p.extent[n]);
        let at = if vertical { Box2::new(rect.l, a, rect.r, b) } else { Box2::new(a, rect.t, b, rect.b) };
        let open = if more.is_empty() { widgets[index].open_mode() } else { crate::model::bar_widgets::Open::Click };
        out.push(Slot { index, kind: item.kind, side, zone: item.zone, form, at, step: p.step, floats: p.counts[n], open, more });
    }
    out
}

/// **Every widget's slot** on every band edge of `layout`: in the widget's zone, honouring its
/// monitor filter; `content` says what a widget shows (and for which orientation), `None` for a
/// widget that has nothing to show here. Slots come edge by edge, in zone order, then list order.
pub fn slots(
    s: &ShellSettings,
    layout: &Layout,
    m: &dyn TextMeasurer,
    mon: WhichMonitor,
    content: &dyn Fn(&Widget, bool) -> Option<Natural>,
) -> Vec<Slot> {
    let mut out = Vec::new();
    for side in SIDES {
        let edge = s.edge(side);
        let Some(rect) = layout.edges[side as usize].filter(|_| edge.state == EdgeState::Band) else { continue };
        out.extend(edge_slots(side, rect, &edge.widgets, m, mon, content));
    }
    out
}
