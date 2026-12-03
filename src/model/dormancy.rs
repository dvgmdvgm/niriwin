//! Native-desktop dormancy: **a state of the model**, not a switch in the shell.
//!
//! The program binds to the native (Windows) virtual desktop it started on and is
//! dormant on every other one: it hears the keyboard and holds the model, but adopts
//! nothing, moves nothing, parks nothing and raises no curtain (CONTEXT.md).
//!
//! Two measured facts (issue 14) are what let this be a *gate* rather than a mechanism:
//!
//! * a window on a foreign native desktop is `DWM_CLOAKED_SHELL`, and the selection
//!   predicate already refuses a cloaked window - so a managed window carried to
//!   another desktop is **released for free**, without one line of code about desktops,
//!   and a returning one is a fresh adoption because release is one-directional;
//! * our own overlays are cloaked there too, and moving a foreign desktop's window is
//!   `ACCESS_DENIED` - there is nothing useful to do over there even if we wanted to.
//!
//! Dormancy therefore adds exactly one rule: **while dormant no event reaches the
//! layout and no intent leaves it.** Nothing is recorded either, which is precisely why
//! waking is a full rescan and never a replay - there is nothing to catch up on,
//! because nothing happened that the program authored.

use crate::model::events::DomainEvent;
use crate::model::intents::{Diagnostic, PlacementIntent};

/// Which native desktop the model is awake on. Not a desktop identity - the shell owns
/// that, along with the GUID in the startup diagnostic. Here it is one bit: ours, or
/// somebody else's.
#[derive(Clone, Copy, Debug)]
pub struct Dormancy {
    awake: bool,
}

impl Default for Dormancy {
    fn default() -> Self {
        Dormancy::new()
    }
}

impl Dormancy {
    /// Awake: the program starts on the desktop it binds to, by definition.
    pub fn new() -> Self {
        Dormancy { awake: true }
    }

    pub fn awake(self) -> bool {
        self.awake
    }

    /// The gate every event passes before the layout sees it.
    ///
    /// `None` means "carry on". `Some(intents)` means the event stops here and those
    /// intents are everything it produced - which, for every event seen while dormant,
    /// is nothing at all.
    ///
    /// The only event that is answered here rather than passed on is the desktop
    /// change itself: it is not a placement, it is the gate moving.
    pub fn gate(&mut self, event: &DomainEvent) -> Option<Vec<PlacementIntent>> {
        match event {
            DomainEvent::DesktopChanged { ours, .. } => {
                let moved = self.awake != *ours;
                self.awake = *ours;
                // Worth one line in the session log, and only when it actually
                // changed: the shell may re-assert the same answer at any time.
                Some(if moved {
                    vec![PlacementIntent::Diagnostic(Diagnostic::Dormant { ours: *ours })]
                } else {
                    Vec::new()
                })
            }
            // Awake: the layout answers, as it always has.
            _ if self.awake => None,
            // Dormant: heard, held, and answered with nothing.
            _ => Some(Vec::new()),
        }
    }
}
