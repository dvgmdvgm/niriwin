//! **Material Symbols' most visible shapes, drawn** - for a machine without Material Symbols
//! Rounded in `.\data\fonts\`. Segoe Fluent Icons has stand-ins for many names, but its
//! thin strokes are a different family; the glyphs the video shows largest (the dashboard's
//! tabs, the bar's status, the session menu, media transport, the launcher's search) are
//! drawn here on Material's own 24-unit grid with its 2-unit rounded strokes. Everything
//! else falls back to the font.

use crate::model::frame::{Box2, Cmd, Outline};
use crate::shell::frame::gfx;
use crate::shell::paint::Kit;

enum P {
    Line(f32, f32, f32, f32),
    /// A polyline; closed when the flag says so.
    Poly(&'static [(f32, f32)], bool),
    /// A filled polygon.
    Fill(&'static [(f32, f32)]),
    Circle(f32, f32, f32),
    Dot(f32, f32, f32),
    /// Centre, radius, start degrees (0 = 3 o'clock, clockwise), sweep.
    Arc(f32, f32, f32, f32, f32),
    RRect(f32, f32, f32, f32, f32),
    FillRRect(f32, f32, f32, f32, f32),
}

use P::*;

fn shape(name: &str, filled: bool) -> Option<Vec<P>> {
    Some(match name {
        "dashboard" | "grid_view" if filled => vec![FillRRect(3.0, 3.0, 11.0, 13.0, 1.2), FillRRect(3.0, 15.0, 11.0, 21.0, 1.2), FillRRect(13.0, 3.0, 21.0, 9.0, 1.2), FillRRect(13.0, 11.0, 21.0, 21.0, 1.2)],
        "dashboard" | "grid_view" => vec![RRect(4.0, 4.0, 10.0, 12.0, 1.0), RRect(4.0, 16.0, 10.0, 20.0, 1.0), RRect(14.0, 4.0, 20.0, 8.0, 1.0), RRect(14.0, 12.0, 20.0, 20.0, 1.0)],
        "queue_music" => vec![Line(3.0, 6.0, 13.0, 6.0), Line(3.0, 10.0, 13.0, 10.0), Line(3.0, 14.0, 9.5, 14.0), Line(17.0, 6.0, 17.0, 16.0), Line(17.0, 6.0, 21.0, 6.0), Dot(14.7, 16.6, 2.6)],
        "music_note" => vec![Line(14.0, 4.0, 14.0, 16.0), Line(14.0, 4.0, 19.0, 4.0), Dot(10.5, 16.8, 3.4)],
        "speed" => vec![Arc(12.0, 13.0, 8.5, 140.0, 260.0), Line(12.0, 13.0, 15.8, 9.0), Dot(12.0, 13.0, 1.7)],
        "workspaces" => vec![Circle(12.0, 6.6, 3.0), Circle(6.8, 16.4, 3.0), Circle(17.2, 16.4, 3.0)],
        "power_settings_new" => vec![Line(12.0, 3.0, 12.0, 11.0), Arc(12.0, 13.0, 7.6, -55.0, 290.0)],
        "logout" => vec![Poly(&[(11.0, 4.0), (5.0, 4.0), (5.0, 20.0), (11.0, 20.0)], false), Line(9.0, 12.0, 20.0, 12.0), Poly(&[(16.0, 8.0), (20.0, 12.0), (16.0, 16.0)], false)],
        "downloading" => vec![
            Arc(12.0, 12.0, 8.6, -70.0, 50.0),
            Arc(12.0, 12.0, 8.6, -5.0, 50.0),
            Arc(12.0, 12.0, 8.6, 60.0, 50.0),
            Arc(12.0, 12.0, 8.6, 125.0, 50.0),
            Arc(12.0, 12.0, 8.6, 190.0, 50.0),
            Line(12.0, 7.0, 12.0, 15.5),
            Poly(&[(8.6, 12.2), (12.0, 15.6), (15.4, 12.2)], false),
        ],
        "cached" | "refresh" => vec![
            Arc(12.0, 12.0, 7.4, 200.0, 140.0),
            Poly(&[(18.4, 5.0), (19.0, 8.6), (15.6, 9.0)], false),
            Arc(12.0, 12.0, 7.4, 20.0, 140.0),
            Poly(&[(5.6, 19.0), (5.0, 15.4), (8.4, 15.0)], false),
        ],
        "wifi" | "signal_wifi_4_bar" => vec![Fill(&WEDGE)],
        "wifi_off" | "signal_wifi_off" => vec![Poly(&WEDGE, true), Line(3.5, 3.5, 20.5, 20.5)],
        "bluetooth" | "bluetooth_connected" => vec![Poly(&[(7.0, 7.5), (16.5, 16.5), (12.0, 21.0), (12.0, 3.0), (16.5, 7.5), (7.0, 16.5)], false)],
        "bluetooth_disabled" => vec![Poly(&[(7.0, 7.5), (16.5, 16.5), (12.0, 21.0), (12.0, 3.0), (16.5, 7.5), (7.0, 16.5)], false), Line(4.0, 4.0, 20.0, 20.0)],
        "skip_previous" => vec![Line(6.5, 6.0, 6.5, 18.0), Fill(&[(18.0, 6.5), (18.0, 17.5), (9.5, 12.0)])],
        "skip_next" => vec![Line(17.5, 6.0, 17.5, 18.0), Fill(&[(6.0, 6.5), (6.0, 17.5), (14.5, 12.0)])],
        "play_arrow" => vec![Fill(&[(8.0, 5.5), (8.0, 18.5), (18.5, 12.0)])],
        "pause" => vec![FillRRect(6.5, 5.0, 10.0, 19.0, 1.0), FillRRect(14.0, 5.0, 17.5, 19.0, 1.0)],
        "search" | "manage_search" => vec![Circle(10.0, 10.0, 6.0), Line(14.6, 14.6, 20.0, 20.0)],
        "close" => vec![Line(6.0, 6.0, 18.0, 18.0), Line(18.0, 6.0, 6.0, 18.0)],
        "calendar_month" | "calendar_today" => vec![
            RRect(4.0, 5.0, 20.0, 20.5, 2.0),
            Line(4.0, 9.5, 20.0, 9.5),
            Line(8.0, 3.0, 8.0, 6.0),
            Line(16.0, 3.0, 16.0, 6.0),
            Dot(8.0, 13.5, 1.1),
            Dot(12.0, 13.5, 1.1),
            Dot(16.0, 13.5, 1.1),
            Dot(8.0, 17.0, 1.1),
            Dot(12.0, 17.0, 1.1),
            Dot(16.0, 17.0, 1.1),
        ],
        "desktop_windows" | "desktop_mac" | "screenshot_monitor" => vec![RRect(3.0, 4.0, 21.0, 16.0, 1.5), Line(12.0, 16.0, 12.0, 20.0), Line(8.0, 20.0, 16.0, 20.0)],
        "web_asset" | "window" | "select_window" => vec![RRect(3.0, 5.0, 21.0, 19.0, 1.5), Line(3.0, 9.0, 21.0, 9.0)],
        "person" | "account_circle" => vec![Circle(12.0, 8.0, 4.0), Arc(12.0, 22.0, 8.0, 195.0, 150.0)],
        "info" => vec![Circle(12.0, 12.0, 8.6), Dot(12.0, 8.0, 1.25), Line(12.0, 11.0, 12.0, 16.5)],
        "expand_more" | "keyboard_arrow_down" => vec![Poly(&[(7.0, 10.0), (12.0, 15.0), (17.0, 10.0)], false)],
        "expand_less" | "keyboard_arrow_up" => vec![Poly(&[(7.0, 14.0), (12.0, 9.0), (17.0, 14.0)], false)],
        "chevron_right" => vec![Poly(&[(10.0, 7.0), (15.0, 12.0), (10.0, 17.0)], false)],
        "chevron_left" => vec![Poly(&[(14.0, 7.0), (9.0, 12.0), (14.0, 17.0)], false)],
        "volume_up" => vec![Fill(&SPEAKER), Arc(13.0, 12.0, 3.6, -50.0, 100.0), Arc(13.0, 12.0, 7.2, -50.0, 100.0)],
        "volume_down" | "volume_mute" => vec![Fill(&SPEAKER), Arc(13.0, 12.0, 3.6, -50.0, 100.0)],
        "volume_off" | "no_sound" => vec![Fill(&SPEAKER), Line(15.0, 9.0, 21.0, 15.0), Line(21.0, 9.0, 15.0, 15.0)],
        "brightness_6" | "brightness_high" | "brightness_5" | "brightness_4" | "brightness_7" | "light_mode" | "clear_day" | "sunny" => vec![
            Circle(12.0, 12.0, 4.0),
            Line(12.0, 2.0, 12.0, 4.0),
            Line(12.0, 20.0, 12.0, 22.0),
            Line(2.0, 12.0, 4.0, 12.0),
            Line(20.0, 12.0, 22.0, 12.0),
            Line(4.9, 4.9, 6.3, 6.3),
            Line(17.7, 17.7, 19.1, 19.1),
            Line(4.9, 19.1, 6.3, 17.7),
            Line(17.7, 6.3, 19.1, 4.9),
        ],
        "lock" => vec![FillRRect(5.5, 10.5, 18.5, 20.5, 2.0), Arc(12.0, 10.5, 4.0, 180.0, 180.0)],
        "mic" => vec![RRect(9.0, 3.0, 15.0, 14.0, 3.0), Arc(12.0, 11.0, 6.5, 0.0, 180.0), Line(12.0, 17.5, 12.0, 21.0)],
        "coffee" => vec![RRect(4.0, 8.0, 16.0, 19.0, 2.5), Arc(16.0, 12.5, 3.0, -90.0, 180.0), Line(7.0, 3.5, 7.0, 5.5), Line(10.0, 3.5, 10.0, 5.5), Line(13.0, 3.5, 13.0, 5.5)],
        "apps" => vec![
            Dot(6.0, 6.0, 1.8),
            Dot(12.0, 6.0, 1.8),
            Dot(18.0, 6.0, 1.8),
            Dot(6.0, 12.0, 1.8),
            Dot(12.0, 12.0, 1.8),
            Dot(18.0, 12.0, 1.8),
            Dot(6.0, 18.0, 1.8),
            Dot(12.0, 18.0, 1.8),
            Dot(18.0, 18.0, 1.8),
        ],
        "cloud" | "partly_cloudy_day" | "partly_cloudy_night" | "foggy" | "rainy" | "weather_snowy" | "thunderstorm" => vec![
            Arc(9.0, 13.5, 4.5, 90.0, 180.0),
            Arc(13.5, 10.5, 5.5, 200.0, 150.0),
            Arc(17.5, 14.5, 3.5, 270.0, 180.0),
            Line(9.0, 18.0, 17.5, 18.0),
        ],
        "balance" => vec![Line(12.0, 4.0, 12.0, 20.0), Line(8.0, 20.0, 16.0, 20.0), Line(5.0, 7.0, 19.0, 7.0), Arc(5.5, 12.0, 3.0, 0.0, 180.0), Arc(18.5, 12.0, 3.0, 0.0, 180.0), Line(5.5, 7.0, 3.0, 12.0), Line(5.5, 7.0, 8.0, 12.0), Line(18.5, 7.0, 16.0, 12.0), Line(18.5, 7.0, 21.0, 12.0)],
        "energy_savings_leaf" | "eco" => vec![Arc(13.0, 13.0, 8.0, 180.0, 90.0), Arc(5.0, 5.0, 8.0, 0.0, 90.0), Line(6.0, 18.0, 13.0, 11.0)],
        "headphones" => vec![Arc(12.0, 12.5, 8.0, 180.0, 180.0), FillRRect(3.0, 12.5, 7.5, 20.0, 1.8), FillRRect(16.5, 12.5, 21.0, 20.0, 1.8)],
        "hearing_disabled" => vec![RRect(3.0, 6.0, 15.0, 15.0, 1.5), Line(6.5, 18.5, 12.0, 18.5), Line(17.5, 13.0, 22.0, 18.0), Line(22.0, 13.0, 17.5, 18.0)],
        "center_focus_strong" => vec![
            Poly(&[(3.5, 8.0), (3.5, 3.5), (8.0, 3.5)], false),
            Poly(&[(16.0, 3.5), (20.5, 3.5), (20.5, 8.0)], false),
            Poly(&[(20.5, 16.0), (20.5, 20.5), (16.0, 20.5)], false),
            Poly(&[(8.0, 20.5), (3.5, 20.5), (3.5, 16.0)], false),
            Dot(12.0, 12.0, 4.0),
        ],
        "shield" => vec![Poly(&[(12.0, 3.0), (19.5, 6.0), (19.5, 12.0), (16.8, 17.2), (12.0, 21.0), (7.2, 17.2), (4.5, 12.0), (4.5, 6.0)], true)],
        "block" => vec![Circle(12.0, 12.0, 8.4), Line(6.2, 6.2, 17.8, 17.8)],
        "rocket_launch" => vec![
            Poly(&[(9.5, 14.5), (14.0, 6.0), (19.5, 4.5), (18.0, 10.0), (9.5, 14.5)], true),
            Poly(&[(9.5, 14.5), (6.0, 13.5), (9.0, 10.0), (11.5, 10.5)], false),
            Poly(&[(9.5, 14.5), (10.5, 18.0), (14.0, 15.0), (13.5, 12.5)], false),
            Line(4.5, 19.5, 7.0, 17.0),
        ],
        _ => return None,
    })
}

const WEDGE: [(f32, f32); 5] = [(12.0, 20.5), (2.2, 8.6), (6.5, 5.2), (17.5, 5.2), (21.8, 8.6)];
const SPEAKER: [(f32, f32); 6] = [(3.0, 9.0), (7.0, 9.0), (11.5, 4.5), (11.5, 19.5), (7.0, 15.0), (3.0, 15.0)];

/// Whether an icon of this name can be drawn on a machine without the font.
pub fn known(name: &str) -> bool {
    shape(name, false).is_some() || gfx::fluent(name).is_some()
}

/// Draw `name` centred on (`cx`, `cy`) at `size` px (the em); `false` if it has no shape here.
pub fn draw(kit: &Kit, name: &str, cx: f32, cy: f32, size: f32, rgb: u32, alpha: f32, filled: bool) -> bool {
    let Some(parts) = shape(name, filled) else { return false };
    // Material Symbols draw their 24-unit box a little larger than the em the size names
    // (measured against the video's tab icons: 20 px at a 13.5 pt label row).
    let u = size / 20.0;
    let x = |v: f32| cx + (v - 12.0) * u;
    let y = |v: f32| cy + (v - 12.0) * u;
    let w = 2.0 * u;
    for p in parts {
        match p {
            Line(x0, y0, x1, y1) => gfx::line(kit, x(x0), y(y0), x(x1), y(y1), w, rgb, alpha, true),
            Poly(pts, closed) => {
                let mut o: Outline = pts.iter().enumerate().map(|(i, (a, b))| if i == 0 { Cmd::Move(x(*a), y(*b)) } else { Cmd::Line(x(*a), y(*b)) }).collect();
                if closed {
                    o.push(Cmd::Close);
                }
                gfx::stroke_outline(kit, &o, w, rgb, alpha);
            }
            Fill(pts) => {
                let mut o: Outline = pts.iter().enumerate().map(|(i, (a, b))| if i == 0 { Cmd::Move(x(*a), y(*b)) } else { Cmd::Line(x(*a), y(*b)) }).collect();
                o.push(Cmd::Close);
                gfx::fill_outline(kit, &o, rgb, alpha);
                gfx::stroke_outline(kit, &o, u * 1.2, rgb, alpha);
            }
            Circle(a, b, r) => gfx::arc(kit, x(a), y(b), r * u, 0.0, 359.9, w, rgb, alpha),
            Dot(a, b, r) => gfx::fill_circle(kit, x(a), y(b), r * u, rgb, alpha),
            Arc(a, b, r, s, sw) => gfx::arc(kit, x(a), y(b), r * u, s, sw, w, rgb, alpha),
            RRect(l, t, r, b, rad) => gfx::stroke_rrect(kit, Box2::new(x(l), y(t), x(r), y(b)), rad * u, w, rgb, alpha),
            FillRRect(l, t, r, b, rad) => gfx::fill_rrect(kit, Box2::new(x(l), y(t), x(r), y(b)), rad * u, rgb, alpha),
        }
    }
    true
}
