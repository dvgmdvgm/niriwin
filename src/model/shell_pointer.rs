//! **What is under the pointer**, the shell's one answer (one-shell spec, Geometry and pointer):
//! a point on a monitor, the laid-out widget slots of every edge, the parts inside them and the
//! open drawers in; one verdict out. Hover, click, wheel and a drawer's hover-out all ask it, on
//! every edge. Pure: boxes and a point, in the monitor's device pixels.

use crate::model::frame::Box2;
use crate::model::shell_slots::Slot;

/// An action slot inside a widget: a workspace pill, a column's icon, a tray icon. `id` is the
/// painter's name for it; `slot` the widget it stands in (an index into the slots), `None` for a
/// part that belongs to no widget (a transition zone of a content drag).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part<P> {
    pub slot: Option<usize>,
    pub at: Box2,
    pub id: P,
}

/// What is under a point. Indices point into the inputs of [`resolve`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Under<P> {
    Empty,
    /// The `n`th open drawer.
    Drawer(usize),
    /// A widget's slot, which carries its edge and zone.
    Slot(usize),
    /// A part, inside the slot it names.
    Part { slot: Option<usize>, id: P },
}

/// **The verdict.** A drawer floats over the bands and wins; then the part (the last one laid
/// wins, as the last one drawn is on top), then the widget's slot; else nothing.
pub fn resolve<P: Copy>(slots: &[Slot], parts: &[Part<P>], drawers: &[Box2], x: f32, y: f32) -> Under<P> {
    if let Some(n) = drawers.iter().rposition(|d| d.contains(x, y)) {
        return Under::Drawer(n);
    }
    if let Some(p) = parts.iter().rev().find(|p| p.at.contains(x, y)) {
        return Under::Part { slot: p.slot, id: p.id };
    }
    slots.iter().position(|s| s.at.contains(x, y)).map_or(Under::Empty, Under::Slot)
}

/// The widget panel that is out: which widget (its edge and place in the edge's list) and whether
/// the pointer's resting on it opened it (a click-opened panel stays until asked again).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Out {
    pub side: crate::model::shell_config::Side,
    pub index: usize,
    pub by_hover: bool,
}

/// What a pointer move does to the widget panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelMove {
    Keep,
    /// Open the panel of the `n`th slot (a panel out makes way: one drawer per edge).
    Open(usize),
    Close,
}

/// **Hover opens a hover-mode panel and hover-out closes it**, from the verdict alone: a hover-mode
/// widget with a panel opens when the pointer is on it; a panel it opened closes when the pointer is
/// on neither that widget nor a drawer (the catcher's mouse-leave brings `Under::Empty`, so no cursor
/// is ever polled). A click-mode widget never opens on hover; a click-opened panel stays.
pub fn panel_move<P>(slots: &[Slot], under: &Under<P>, out: Option<Out>) -> PanelMove {
    let on = match *under {
        Under::Slot(n) | Under::Part { slot: Some(n), .. } => Some(n),
        _ => None,
    };
    let is_out = |s: &Slot| out.is_some_and(|o| (o.side, o.index) == (s.side, s.index));
    if let Some((n, s)) = on.map(|n| (n, &slots[n])) {
        if s.open == crate::model::bar_widgets::Open::Hover && s.kind.panel().is_some() && !is_out(s) {
            return PanelMove::Open(n);
        }
        if is_out(s) {
            return PanelMove::Keep;
        }
    }
    match (out, under) {
        (Some(o), u) if o.by_hover && !matches!(u, Under::Drawer(_)) => PanelMove::Close,
        _ => PanelMove::Keep,
    }
}

/// **The panel a press or a hover at (`x`, `y`) on `slot` asks for**: the widget's own, or for the
/// Status widget the one of the glyph under the point - network, Bluetooth, battery, in thirds
/// along its edge, as the painter lays the glyphs.
pub fn panel_under(slot: &Slot, x: f32, y: f32) -> Option<crate::model::bar_widgets::Panel> {
    use crate::model::bar_widgets::{Kind, Panel};
    use crate::model::shell_config::Side;
    if slot.kind != Kind::Status {
        return slot.kind.panel();
    }
    let frac = if matches!(slot.side, Side::Left | Side::Right) { (y - slot.at.t) / slot.at.h().max(1.0) } else { (x - slot.at.l) / slot.at.w().max(1.0) };
    Some([Panel::Network, Panel::Bluetooth, Panel::Battery][((frac * 3.0).floor().max(0.0) as usize).min(2)])
}

/// **The edge and zone a point is on**: the edge whose box holds it (band or rim; the boxes do not
/// overlap, so on a corner the edge the pointer is on decides) and the third of that edge along
/// it - start, middle, end. `None`: not on any edge.
pub fn zone_at(edges: &[Option<Box2>; 4], x: f32, y: f32) -> Option<(crate::model::shell_config::Side, crate::model::bar_widgets::Zone)> {
    use crate::model::bar_widgets::ZONES;
    use crate::model::shell_config::{Side, SIDES};
    let (side, b) = SIDES.into_iter().find_map(|s| edges[s as usize].filter(|b| b.contains(x, y)).map(|b| (s, b)))?;
    let (at, from, len) = if matches!(side, Side::Top | Side::Bottom) { (x, b.l, b.w()) } else { (y, b.t, b.h()) };
    Some((side, ZONES[(((at - from) / len.max(1.0) * 3.0) as usize).min(2)]))
}

/// **What a press does by the edge's bindings**, after the pointer resolution: a widget's own
/// binding for the button wins; a widget without one keeps its own behaviour (`own`), and falls to
/// the zone's binding only when it has none for that button; the empty strip and rims (`widget`
/// `None`) use the zone's. `None`: nothing is bound.
pub fn binding(
    edge: &crate::model::shell_config::Edge,
    zone: crate::model::bar_widgets::Zone,
    widget: Option<&crate::model::bar_widgets::Widget>,
    own: bool,
    button: crate::model::bar_widgets::Button,
) -> Option<crate::model::actions::Action> {
    if let Some(a) = widget.and_then(|w| w.action(button)) {
        return Some(a);
    }
    if own {
        return None;
    }
    edge.zones[zone as usize][button as usize]
}

/// The least a target measures on screen, each way, however thin it is drawn.
pub const MIN_HIT: f32 = 12.0;

/// `b` grown about its centre to at least `min` each way.
pub fn inflate(b: Box2, min: f32) -> Box2 {
    let (cx, cy) = ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0);
    let (hw, hh) = (b.w().max(min) / 2.0, b.h().max(min) / 2.0);
    Box2::new(cx - hw, cy - hh, cx + hw, cy + hh)
}

/// **The target under a point** once each is inflated to `min`: of those that overlap, the last
/// (the one drawn on top) wins.
pub fn top_hit<T: Copy>(targets: &[(T, Box2)], min: f32, x: f32, y: f32) -> Option<T> {
    targets.iter().rev().find(|(_, b)| inflate(*b, min).contains(x, y)).map(|t| t.0)
}
