//! **The edge-scroll rule**, niri's `DndEdgeViewScroll`: a pointer pushed into a band at an edge
//! pulls the picture along, harder the deeper it goes. One rule for every surface that has it;
//! a surface supplies its band, delay and top speed ([`Edge`]) and what it scrolls.
//!
//! The ramp is [`ramp`]; the clock is [`Clock`]: the delay is counted from the first tick in
//! the band, and leaving the band resets it. The live strip's own use is `Layout::strip_edge_tick`.

/// One edge's numbers. `band` is measured from the edge of the screen, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub band: f64,
    pub delay_ms: u64,
    /// Pixels per second at the very edge.
    pub max_speed: f64,
}

/// How long a load rests over a window (live strip) or a tile (overview) before it activates it
/// (niri's 750 ms; not `hold-ms`).
pub const NIRI_HOLD_MS: u64 = 750;

/// niri's defaults for the view (left and right) bands.
pub const VIEW: Edge = Edge { band: 30.0, delay_ms: 100, max_speed: 1500.0 };
/// niri's defaults for the workspace (top and bottom) bands.
pub const WORKSPACE: Edge = Edge { band: 50.0, delay_ms: 100, max_speed: 1500.0 };

/// How hard a pointer pulls, `-1` at the low edge to `1` at the high one, zero between the two
/// bands. `from_low` and `from_high` are the distances to each edge; linear in the depth.
pub fn ramp(from_low: f64, from_high: f64, band: f64) -> f64 {
    if from_low < 0.0 || from_high < 0.0 {
        0.0
    } else if from_low < band {
        -(1.0 - from_low / band)
    } else if from_high < band {
        1.0 - from_high / band
    } else {
        0.0
    }
}

/// The delay and the speed of one running scroll.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clock {
    entered: Option<u64>,
    ticked: u64,
    /// Signed pixels per second right now; zero in the delay and out of the band.
    pub speed: f64,
}

impl Clock {
    /// One tick with the pull the pointer has now: the signed pixels to move since the last tick.
    pub fn tick(&mut self, pull: f64, at_ms: u64, edge: &Edge) -> f64 {
        let last = std::mem::replace(&mut self.ticked, at_ms);
        if pull == 0.0 {
            (self.entered, self.speed) = (None, 0.0);
            return 0.0;
        }
        let ready = *self.entered.get_or_insert(at_ms) + edge.delay_ms;
        if at_ms < ready {
            self.speed = 0.0;
            return 0.0;
        }
        self.speed = pull * edge.max_speed;
        // The delay itself is not travelled.
        self.speed * at_ms.saturating_sub(last.max(ready)) as f64 / 1000.0
    }
}
