//! **The system verbs** (`volume-up`, `volume-down`, `toggle-mute`, `brightness-up`,
//! `brightness-down`): requests to reality like close and minimize, answered here and never by
//! the model. A level moves by the shell-wide `step` percent and the OSD shows its slider; mute
//! toggles the default output and shows the on / off glyph. Brightness goes the way the OSD's own
//! slider goes (`Command::Brightness`, every monitor that answers DDC/CI).

use crate::model::actions::Action;
use crate::shell::frame::{self, drawers_paint, Slider};

/// Performs `action` if it is one of the shell's own and says whether it was (`false`: not ours).
pub fn run(action: Action, step: u32) -> bool {
    let pct = step as f32 / 100.0;
    match action {
        Action::VolumeUp => level(Slider::Volume, pct),
        Action::VolumeDown => level(Slider::Volume, -pct),
        Action::BrightnessUp => level(Slider::Brightness, pct),
        Action::BrightnessDown => level(Slider::Brightness, -pct),
        Action::ToggleMute => {
            let muted = !crate::shell::bar_data::current().volume.is_some_and(|(_, m)| m);
            crate::shell::osd_hook::set_mute(muted);
            drawers_paint::mute_glyph(muted);
            frame::osd_event();
        }
        // Not a level, but a verb of the shell like them, on a chord or on a widget's button.
        Action::NextSkin => frame::next_skin(),
        _ => return false,
    }
    true
}

fn level(s: Slider, by: f32) {
    drawers_paint::set_slider(s, drawers_paint::slider_value(s) + by);
    frame::osd_event();
}
