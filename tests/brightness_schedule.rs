//! **The brightness schedule** (`.scratch/frame-fixes/spec.md`, 3. Brightness): six periods of
//! four hours, `[frame]` keys `brightness-schedule` and `brightness-auto`, read, timed and
//! written back without touching the rest of the file.

use niriwin::model::brightness::{label, period_at, save, seconds_to_boundary, DEFAULT_SCHEDULE};
use niriwin::model::config::Config;

#[test]
fn the_day_is_six_periods_of_four_hours() {
    assert_eq!(period_at(0), 0);
    assert_eq!(period_at(4 * 3600 - 1), 0);
    assert_eq!(period_at(4 * 3600), 1);
    assert_eq!(period_at(12 * 3600 + 5), 3);
    assert_eq!(period_at(20 * 3600), 5);
    assert_eq!(period_at(24 * 3600 - 1), 5);
    assert_eq!(label(0), "00:00-04:00");
    assert_eq!(label(2), "08:00-12:00");
    assert_eq!(label(5), "20:00-00:00");
}

#[test]
fn the_next_boundary_is_never_now() {
    assert_eq!(seconds_to_boundary(0), 4 * 3600);
    assert_eq!(seconds_to_boundary(4 * 3600 - 1), 1);
    assert_eq!(seconds_to_boundary(23 * 3600), 3600);
}

#[test]
fn the_keys_are_read_and_a_bad_value_keeps_the_default() {
    let cfg = Config::parse("[frame]\nbrightness-schedule = [10, 20, 30, 40, 50, 60]\nbrightness-auto = true\n");
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    assert_eq!(cfg.frame.brightness_schedule, [10, 20, 30, 40, 50, 60]);
    assert!(cfg.frame.brightness_auto);

    let d = Config::default();
    assert_eq!(d.frame.brightness_schedule, DEFAULT_SCHEDULE);
    assert!(!d.frame.brightness_auto);
    for bad in ["[1, 2, 3]", "[1, 2, 3, 4, 5, 101]", "[1, 2, 3, 4, 5, \"x\"]", "50"] {
        let cfg = Config::parse(&format!("[frame]\nbrightness-schedule = {bad}\n"));
        assert_eq!(cfg.frame.brightness_schedule, DEFAULT_SCHEDULE, "{bad}");
        assert_eq!(cfg.diagnostics.len(), 1, "{bad} is named");
    }
}

#[test]
fn a_save_writes_the_two_keys_and_keeps_everything_else() {
    let text = "# mine\r\n[frame]\r\nthickness = 12 # mine too\r\nbrightness-auto = false\r\n";
    let out = save(text, &[0, 20, 100, 100, 70, 5], true).expect("the file is TOML");
    assert!(out.starts_with("# mine\r\n"), "{out:?}");
    assert!(out.contains("thickness = 12 # mine too\r\n"), "{out:?}");
    assert!(!out.replace("\r\n", "").contains('\n'), "line endings kept: {out:?}");
    let back = Config::parse(&out);
    assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
    assert_eq!(back.frame.brightness_schedule, [0, 20, 100, 100, 70, 5]);
    assert!(back.frame.brightness_auto);
    assert_eq!(back.shell_settings().edges[2].thickness, Some(12.0), "the old key still reads, into the right edge");

    assert!(save("not [ toml", &DEFAULT_SCHEDULE, false).is_none(), "a broken file is never rewritten");
}
