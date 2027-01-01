//! **`[shell]` and `[frame]` in the file** (`.scratch/caelestia-shell/spec.md`, Implementation
//! Decisions): the shell's kind and the Frame shell's settings - their defaults, each key read and
//! written back, a bad value falling back to its own default alone, and a save that writes only
//! what differs from the defaults.

use niriwin::model::config::Config;
use niriwin::model::frame_config::FrameConfig;
use niriwin::model::intents::Diagnostic;
use niriwin::model::settings::{self, Kind, Val, Value};
use niriwin::model::tray_place::{Mode as TrayMode, Tray};

fn ignored(cfg: &Config) -> Vec<String> {
    let mut out: Vec<String> = cfg
        .diagnostics
        .iter()
        .filter_map(|d| match d {
            Diagnostic::ConfigIgnored { key } => Some(key.clone()),
            _ => None,
        })
        .collect();
    out.sort();
    out
}

#[test]
fn the_defaults_are_the_bar_and_caelestias_frame() {
    let f = FrameConfig::default();
    assert_eq!((f.rounding, f.smoothing), (25.0, 20.0));
    assert_eq!(Config::default().animations.scale, 1.0);
    assert!(f.dashboard && f.launcher && f.session && f.osd && f.notifications && f.utilities);
    assert!(f.win_opens_launcher);
    assert!(!f.dangerous_actions);
    assert!(f.hide_taskbar);
    assert_eq!(f.workspaces, 5);
    assert_eq!(f.step, 10, "volume and brightness verbs move by ten percent");
    assert_eq!(f.weather_location, "");
    assert_eq!(f.avatar, "");
    assert_eq!(f.units, "metric");
    assert_eq!(f.tray, Tray::default());

    let cfg = Config::default();
    assert_eq!(cfg.frame, f);
    assert_eq!(Config::parse(""), cfg, "an empty file is the defaults");
}

#[test]
fn shell_kind_is_a_retired_key_read_into_the_one_shell() {
    use niriwin::model::shell_config::EdgeState::{Band, Off, Rim};
    let states = |c: &Config| [0, 1, 2, 3].map(|i| c.shell_settings().edges[i].state);
    assert_eq!(states(&Config::parse("[shell]\n")), [Band, Off, Off, Off]);
    let cfg = Config::parse("[shell]\nkind = \"frame\"\n");
    assert_eq!(states(&cfg), [Band, Band, Rim, Rim]);
    assert!(ignored(&cfg).is_empty());
    let cfg = Config::parse("[shell]\nkind = \"dock\"\nshape = 1\n");
    assert_eq!(states(&cfg), [Band, Off, Off, Off]);
    assert_eq!(ignored(&cfg), vec!["shell.kind", "shell.shape"]);
}

#[test]
fn every_frame_key_is_read_from_the_file() {
    let cfg = Config::parse(
        r##"[frame]
thickness = 12
rounding = 30.5
smoothing = 0
bar-width = 72
transparency = true
opacity = 0.5
scheme-source = "#3366CC"
variant = "fruit-salad"
mode = "dark"
anim-scale = 0
dashboard = false
launcher = false
session = false
osd = false
notifications = false
utilities = false
win-opens-launcher = false
dangerous-actions = true
hide-taskbar = false
workspaces = 8
weather-location = "Valencia"
avatar = "C:\\pics\\me.png"
units = "imperial"
tray-mode = "pinned"
tray-pinned = ["Telegram.exe", "steam.exe"]
tray-hidden = ["onedrive.exe"]
"##,
    );
    assert!(ignored(&cfg).is_empty(), "{:?}", ignored(&cfg));
    let f = &cfg.frame;
    assert_eq!((f.rounding, f.smoothing), (30.5, 0.0));
    // The three old keys read into the edges' thickness and the one animation scale.
    let edges = cfg.shell_settings().edges;
    assert_eq!((edges[2].thickness, edges[3].thickness, edges[1].thickness), (Some(12.0), Some(12.0), Some(72.0)));
    // The Frame look's colour keys are retired: the file above says them and nothing is named.
    assert_eq!(cfg.animations.scale, 0.0, "zero is no animation, and legal");
    assert!(!(f.dashboard || f.launcher || f.session || f.osd || f.notifications || f.utilities));
    assert!(!f.win_opens_launcher && f.dangerous_actions && !f.hide_taskbar);
    assert_eq!(f.workspaces, 8);
    assert_eq!(f.weather_location, "Valencia");
    assert_eq!(f.avatar, "C:\\pics\\me.png");
    assert_eq!(f.units, "imperial");
    // `tray-mode` went onto the Tray widgets (tests/widget_looks_homes.rs); none stands in this file.
    assert_eq!(f.tray.mode, TrayMode::All);
    assert_eq!(f.tray.pinned, ["telegram.exe", "steam.exe"], "names are lower case");
    assert_eq!(f.tray.hidden, ["onedrive.exe"]);
}

#[test]
fn a_bad_value_falls_back_to_its_own_default_and_is_named_and_the_rest_stands() {
    let cfg = Config::parse(
        r##"[frame]
thickness = -3
rounding = 30
anim-scale = "fast"
dashboard = "yes"
workspaces = 0
units = "furlongs"
avatar = 3
tray-mode = "some"
tray-pinned = "telegram.exe"
tray-hidden = [1]
sparkle = 1
"##,
    );
    let d = FrameConfig::default();
    let f = &cfg.frame;
    assert_eq!(f.rounding, 30.0, "a good key beside the bad ones is read");
    assert_eq!(
        (cfg.animations.scale, cfg.shell_settings().edges[2].thickness),
        (1.0, None)
    );
    assert_eq!((f.dashboard, f.workspaces, &f.units, &f.avatar), (d.dashboard, d.workspaces, &d.units, &d.avatar));
    assert_eq!(f.tray, d.tray);
    assert_eq!(
        ignored(&cfg),
        vec![
            "frame.anim-scale",
            "frame.avatar",
            "frame.dashboard",
            "frame.sparkle",
            "frame.thickness",
            "frame.tray-hidden",
            "frame.tray-mode",
            "frame.tray-pinned",
            "frame.units",
            "frame.workspaces",
        ]
    );
    // A section that is not a table is named whole, and the defaults stand.
    let cfg = Config::parse("frame = 3\nshell = \"frame\"\n");
    assert_eq!(cfg.frame, d);
    assert_eq!(ignored(&cfg), vec!["frame", "shell"]);
}

/// A legal value off the default, by the key's own kind.
fn moved(id: &str, kind: Kind, now: &Val) -> Value {
    match kind {
        Kind::Switch => Value::Flag(!matches!(now, Val::Flag(true))),
        Kind::Choice(options) => Value::Chosen(options.iter().copied().find(|o| *now != Val::Word(o)).unwrap()),
        Kind::Colour => Value::Text("#0A0B0C".into()),
        Kind::Line if id.ends_with("-hours") => Value::Text("22:00-07:30".into()),
        Kind::Line if id == "frame.power-programs" => Value::Text("game.exe=performance".into()),
        Kind::Line if id == "frame.program-habits" => Value::Text("game.exe=focus+awake".into()),
        Kind::Line if id == "frame.quick-tiles" => Value::Text("dnd, wifi".into()),
        Kind::Line => Value::Text("Somewhere".into()),
        Kind::Pixels | Kind::Number | Kind::Whole(_) => {
            let (lo, hi) = settings::slider_bounds(id);
            let Val::Num(n) = now else { panic!("{id} holds {now:?}") };
            let mid = f64::from(lo + hi) / 2.0;
            Value::Text(format!("{}", if (mid - n).abs() < 1.0 { mid.floor() + 1.0 } else { mid.floor() }))
        }
    }
}

#[test]
fn each_key_round_trips_through_the_configurator_and_the_file() {
    let keys = settings::frame_keys();
    assert_eq!(keys.len(), 27, "the twenty-seven [frame] keys");
    let shipped = Config::default();
    for id in &keys {
        assert!(id.starts_with("frame."), "{id}");
        let kind = settings::kind_of(id).unwrap_or_else(|| panic!("{id} has no kind"));
        let was = settings::value_of(&shipped, id).unwrap();
        let mut cfg = shipped.clone();
        assert!(settings::edit(&mut cfg, id, &moved(id, kind, &was)), "{id} refused a legal value");
        let now = settings::value_of(&cfg, id).unwrap();
        assert_ne!(now, was, "{id} did not move");
        let out = settings::save(&cfg, "").expect("an empty file is TOML");
        let back = Config::parse(&out);
        assert!(back.diagnostics.is_empty(), "{id} wrote {out}");
        assert_eq!(settings::value_of(&back, id), Some(now), "{id} did not survive:\n{out}");
        // Exactly one line under one section: the key that moved.
        assert_eq!(out.lines().filter(|l| l.contains('=')).count(), 1, "{id} wrote more than itself:\n{out}");
    }
}

#[test]
fn a_save_writes_only_the_keys_that_differ_and_keeps_the_comments() {
    assert_eq!(settings::save(&Config::default(), "").as_deref(), Some(""), "defaults write nothing");

    let text = "# mine\n[shell]\nrounding = 25 # caelestia's\n";
    let mut cfg = Config::parse(text);
    assert!(settings::edit(&mut cfg, "frame.smoothing", &Value::Text("5".into())));
    let out = settings::save(&cfg, text).unwrap();
    assert!(out.starts_with("# mine\n"), "{out}");
    assert!(out.contains("rounding = 25 # caelestia's"), "a key the file holds keeps its line: {out}");
    assert!(out.contains("smoothing = 5"), "{out}");
    assert!(out.contains("[shell]"), "{out}");
    for untouched in ["variant", "mode", "dashboard", "workspaces", "units", "scheme-source", "opacity"] {
        assert!(!out.contains(untouched), "{untouched} was written at its default: {out}");
    }
    let back = Config::parse(&out);
    assert_eq!(back.frame.smoothing, 5.0);
    assert_eq!(settings::save(&back, &out).as_deref(), Some(&*out), "a second save changes nothing");
}

#[test]
fn the_tray_lists_are_typed_as_a_line_and_written_as_arrays() {
    let mut cfg = Config::default();
    assert!(settings::edit(&mut cfg, "frame.tray-pinned", &Value::Text("Telegram.exe, steam.exe".into())));
    assert_eq!(settings::value_of(&cfg, "frame.tray-pinned").unwrap().shown(), "telegram.exe, steam.exe");
    let out = settings::save(&cfg, "").unwrap();
    assert!(out.contains(r#"tray-pinned = ["telegram.exe", "steam.exe"]"#), "{out}");
    assert!(settings::edit(&mut cfg, "frame.tray-pinned", &Value::Text("".into())), "empty is the empty list");
    assert!(cfg.frame.tray.pinned.is_empty());
}

#[test]
fn every_frame_key_has_a_settings_row_on_a_shell_card() {
    for id in settings::frame_keys() {
        let e = settings::entries().iter().find(|e| e.id == id).unwrap_or_else(|| panic!("{id} has no row"));
        assert!(settings::SHELL_CARDS.contains(&e.card), "{id} is on {}", e.card);
        assert!(!e.label.is_empty() && !e.note.is_empty(), "{id}");
        // The file reads its own spelling of the default.
        let (section, name) = id.split_once('.').unwrap();
        let spelled = settings::value_of(&Config::default(), &id).unwrap().spelled();
        let read = Config::parse(&format!("[{section}]\n{name} = {spelled}\n"));
        assert!(read.diagnostics.is_empty(), "{id}: the file refuses `{spelled}`");
    }
}

#[test]
fn step_is_a_shell_wide_percent_read_written_sparsely_and_range_checked() {
    assert_eq!(Config::parse("[shell]
step = 5
").frame.step, 5);
    for bad in ["0", "101", "\"big\"", "2.5"] {
        let cfg = Config::parse(&format!("[shell]
step = {bad}
"));
        assert_eq!(cfg.frame.step, 10, "{bad}");
        assert_eq!(ignored(&cfg), vec!["shell.step"], "{bad}");
    }
    let text = "# mine
[shell]
rounding = 25
";
    let mut cfg = Config::parse(text);
    assert!(settings::edit(&mut cfg, "frame.step", &Value::Text("5".into())));
    let out = settings::save(&cfg, text).unwrap();
    assert!(out.starts_with("# mine
") && out.contains("step = 5"), "{out}");
    assert_eq!(settings::save(&Config::default(), "").as_deref(), Some(""), "the default writes nothing");
}
