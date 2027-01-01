//! **Which services run** (`.scratch/one-shell/spec.md`, "Services"): one function from what is
//! placed to what is wanted, the same in every setup. Pure.

use crate::model::bar_widgets::Kind as W;
use crate::model::drawers::Kind as D;
use crate::model::shell_config::{ShellSettings, DRAWERS_KINDS, SIDES};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Services {
    /// Tray host and tray link (with the tasks hook that rides on the host).
    pub tray: bool,
    pub sysdata: bool,
    pub media_art: bool,
    pub focus_title: bool,
    pub apps: bool,
    pub win_tap: bool,
    pub radios: bool,
    pub visualiser: bool,
}

/// What `s` needs. Nothing is wanted while no edge is on; a drawer counts when its switch is on.
pub fn wanted(s: &ShellSettings, win_opens_launcher: bool) -> Services {
    if !SIDES.iter().any(|d| s.edge(*d).state.is_on()) {
        return Services::default();
    }
    let drawer = |k: D| DRAWERS_KINDS.iter().position(|d| *d == k).is_some_and(|i| s.drawers[i].on);
    let w = |k: W| s.placed(k);
    let launcher = drawer(D::Launcher);
    Services {
        // A task's progress, badge and call for attention come through the host as well.
        tray: w(W::Tray) || w(W::Tasks),
        sysdata: s.desk || w(W::Weather) || w(W::Status) || w(W::QuickSettings) || w(W::Sysmon) || drawer(D::Dashboard),
        media_art: s.desk || w(W::Media) || drawer(D::Dashboard),
        focus_title: w(W::FocusedTitle),
        apps: launcher,
        win_tap: launcher && win_opens_launcher,
        radios: w(W::QuickSettings) || drawer(D::Utilities),
        visualiser: s.desk || w(W::Media) || drawer(D::Dashboard),
    }
}
