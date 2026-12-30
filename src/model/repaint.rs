//! What one render pass paints and what it presents: which monitors, and which rectangles of them.
//! Pure; the shell does the drawing.

use crate::model::frame::Box2;
use crate::model::ids::MonitorId;

/// The monitors the steps of one render pass ask for, each once, in the order first asked.
pub fn one_pass(steps: &[&[MonitorId]]) -> Vec<MonitorId> {
    let mut out: Vec<MonitorId> = Vec::new();
    for m in steps.iter().flat_map(|s| s.iter()) {
        if !out.contains(m) {
            out.push(*m);
        }
    }
    out
}

/// **Where a monitor's two back buffers hold paint.** A flip-model chain of two buffers hands
/// out the one drawn two paints ago, so clearing it means clearing what *it* held; the rest is
/// still transparent. A present is dirty where the new picture or the one on show differs from
/// the other: both footprints.
#[derive(Default, Debug)]
pub struct Footprints {
    /// What the buffer about to be drawn into still holds.
    before: Vec<Box2>,
    /// What the buffer last presented holds.
    last: Vec<Box2>,
}

impl Footprints {
    /// The rectangles to clear before the next paint.
    pub fn stale(&self) -> &[Box2] {
        &self.before
    }

    /// The paint covered `now`; the rectangles to present as dirty. One inside another says nothing:
    /// it would only be cleared twice.
    pub fn done(&mut self, now: Vec<Box2>) -> Vec<Box2> {
        let within = |a: &Box2, b: &Box2| a.l >= b.l && a.t >= b.t && a.r <= b.r && a.b <= b.b;
        let now: Vec<Box2> = now.iter().enumerate().filter(|(i, a)| !now.iter().enumerate().any(|(j, b)| *i != j && within(a, b) && (!within(b, a) || j < *i))).map(|(_, a)| *a).collect();
        let mut present = now.clone();
        for r in &self.last {
            if !present.contains(r) {
                present.push(*r);
            }
        }
        self.before = std::mem::replace(&mut self.last, now);
        present
    }
}
