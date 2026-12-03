//! **Edge-zone bindings** (shell-taskbar ticket 05): every zone of every edge, band or rim, has
//! five optional bindings; the defaults are today's wheel; a widget's own binding wins.

use niriwin::model::actions::Action;
use niriwin::model::bar_widgets::{Button, Kind, Widget, Zone};
use niriwin::model::config::Config;
use niriwin::model::settings::{self, Value};
use niriwin::model::shell_config::Side;
use niriwin::model::shell_layout::{self, Monitor};
use niriwin::model::shell_pointer::{binding, zone_at};

const ZONES: [Zone; 3] = [Zone::Left, Zone::Center, Zone::Right];

fn zone_of(text: &str, side: Side, zone: Zone, b: Button) -> Option<Action> {
    let s = Config::parse(text).shell_settings();
    binding(s.edge(side), zone, None, false, b)
}

#[test]
fn a_file_without_zone_bindings_keeps_the_wheel_on_all_four_edges() {
    for (side, up, down) in [
        (Side::Top, Action::VolumeUp, Action::VolumeDown),
        (Side::Left, Action::VolumeUp, Action::VolumeDown),
        (Side::Bottom, Action::BrightnessUp, Action::BrightnessDown),
        (Side::Right, Action::BrightnessUp, Action::BrightnessDown),
    ] {
        for z in ZONES {
            assert_eq!(zone_of("", side, z, Button::WheelUp), Some(up), "{side:?} {z:?}");
            assert_eq!(zone_of("", side, z, Button::WheelDown), Some(down));
            for b in [Button::Left, Button::Right, Button::Middle] {
                assert_eq!(zone_of("", side, z, b), None);
            }
        }
    }
}

#[test]
fn the_widget_wins_its_own_behaviour_stays_and_the_zone_fills_the_gaps() {
    let cfg = Config::parse("[shell.top]\ncenter-middle = \"toggle-mute\"\ncenter-wheel-up = \"\"\n");
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    let s = cfg.shell_settings();
    let top = s.edge(Side::Top);
    let clock = Widget::new(Kind::Clock, Zone::Center);
    let mut bound = clock.clone();
    bound.on[Button::Middle as usize] = Some(Action::ToggleOverview);
    // The widget's binding wins over the zone's.
    assert_eq!(binding(top, Zone::Center, Some(&bound), false, Button::Middle), Some(Action::ToggleOverview));
    // Without one: own behaviour keeps the press, none falls to the zone.
    assert_eq!(binding(top, Zone::Center, Some(&clock), true, Button::Middle), None);
    assert_eq!(binding(top, Zone::Center, Some(&clock), false, Button::Middle), Some(Action::ToggleMute));
    // The empty strip uses the zone's; an explicit "" unbinds the default; the other zones keep it.
    assert_eq!(binding(top, Zone::Center, None, false, Button::Middle), Some(Action::ToggleMute));
    assert_eq!(binding(top, Zone::Center, None, false, Button::WheelUp), None);
    assert_eq!(binding(top, Zone::Left, None, false, Button::WheelUp), Some(Action::VolumeUp));
    assert_eq!(binding(top, Zone::Center, None, false, Button::Right), None);
}

#[test]
fn a_band_and_a_rim_are_found_by_edge_and_third() {
    let s = Config::parse("[shell.left]\nstate = \"rim\"\n[shell.bottom]\nstate = \"rim\"\n").shell_settings();
    let l = shell_layout::layout(&s, &Monitor::new(1800.0, 1000.0, 1.0));
    // Top band, left and bottom rims; the right edge is off.
    assert_eq!(zone_at(&l.edges, 100.0, 10.0), Some((Side::Top, Zone::Left)));
    assert_eq!(zone_at(&l.edges, 900.0, 10.0), Some((Side::Top, Zone::Center)));
    assert_eq!(zone_at(&l.edges, 1700.0, 10.0), Some((Side::Top, Zone::Right)));
    assert_eq!(zone_at(&l.edges, 3.0, 100.0), Some((Side::Left, Zone::Left)));
    assert_eq!(zone_at(&l.edges, 3.0, 500.0), Some((Side::Left, Zone::Center)));
    assert_eq!(zone_at(&l.edges, 3.0, 900.0), Some((Side::Left, Zone::Right)));
    assert_eq!(zone_at(&l.edges, 900.0, 995.0), Some((Side::Bottom, Zone::Center)));
    // The hole, and a corner: the edge the pointer is on decides.
    assert_eq!(zone_at(&l.edges, 900.0, 500.0), None);
    assert_eq!(zone_at(&l.edges, 3.0, 3.0), Some((Side::Top, Zone::Left)));
}

#[test]
fn zone_bindings_read_and_write_surgically_and_sparsely() {
    let old = "[shell]\nkind = \"frame\"\n";
    let cfg = Config::parse(old);
    assert!(!settings::save(&cfg, old).unwrap().contains("wheel"));

    let mut cfg = Config::parse(old);
    assert!(settings::edit(&mut cfg, "shell.top.center-middle", &Value::Text("toggle-mute".into())));
    // The default, set explicitly, is not written; an unbound default is.
    assert!(settings::edit(&mut cfg, "shell.right.left-wheel-up", &Value::Text("brightness-up".into())));
    assert!(settings::edit(&mut cfg, "shell.bottom.right-wheel-down", &Value::Text(String::new())));
    assert!(!settings::edit(&mut cfg, "shell.top.center-middle", &Value::Text("no-such-verb".into())));
    assert!(!settings::edit(&mut cfg, "shell.top.middle-middle", &Value::Text("toggle-mute".into())));
    let out = settings::save(&cfg, old).unwrap();
    assert!(out.contains("center-middle = \"toggle-mute\""), "{out}");
    assert!(out.contains("right-wheel-down = \"\""), "{out}");
    assert!(!out.contains("left-wheel-up"), "{out}");
    let back = Config::parse(&out);
    assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
    assert_eq!(cfg.shell_settings(), back.shell_settings());
    let b = back.shell_settings();
    assert_eq!(binding(b.edge(Side::Top), Zone::Center, None, false, Button::Middle), Some(Action::ToggleMute));
    assert_eq!(binding(b.edge(Side::Bottom), Zone::Right, None, false, Button::WheelDown), None);
}
