//! **The brightness schedule** (`.scratch/frame-fixes/spec.md`, 3. Brightness): the day in six
//! periods of four hours, each with its percent, and the `[frame]` keys that hold them.
//! Pure: the clock comes in as seconds since local midnight, the file as text.
//!
//! ```toml
//! [shell]
//! brightness-schedule = [20, 40, 80, 100, 70, 40]  # 00-04, 04-08, .., 20-00
//! brightness-auto = false
//! ```

use toml_edit::Item;

/// Periods in a day, and seconds in one.
pub const PERIODS: usize = 6;
const PERIOD: u32 = 4 * 3600;

pub const DEFAULT_SCHEDULE: [u32; PERIODS] = [20, 40, 80, 100, 70, 40];

/// The period `seconds` after local midnight falls in.
pub fn period_at(seconds: u32) -> usize {
    (seconds / PERIOD).min(PERIODS as u32 - 1) as usize
}

/// Seconds until the next period starts; never zero.
pub fn seconds_to_boundary(seconds: u32) -> u32 {
    PERIOD - seconds % PERIOD
}

/// `"08:00-12:00"`.
pub fn label(period: usize) -> String {
    let h = period as u32 * 4;
    format!("{:02}:00-{:02}:00", h, (h + 4) % 24)
}

/// `brightness-schedule`'s value: six whole percents, 0 to 100.
pub fn parse(value: &Item) -> Option<[u32; PERIODS]> {
    let list = value.as_array()?;
    let all: Vec<u32> = list.iter().map(|v| v.as_integer().filter(|n| (0..=100).contains(n)).map(|n| n as u32)).collect::<Option<_>>()?;
    all.try_into().ok()
}

/// The two keys written into `text`, everything else kept; `None` for a file that is not TOML.
pub fn save(text: &str, schedule: &[u32; PERIODS], auto: bool) -> Option<String> {
    use crate::model::config::{remove_empty_table, remove_key, write_key};
    let list = schedule.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
    // The keys live in `[shell]`; the old `[frame]` ones go.
    let out = remove_key(&remove_key(text, "frame.brightness-schedule")?, "frame.brightness-auto")?;
    let out = write_key(&out, "shell.brightness-schedule", &format!("[{list}]"))?;
    let out = write_key(&out, "shell.brightness-auto", if auto { "true" } else { "false" })?;
    let out = remove_empty_table(&out, "frame")?;
    Some(crate::model::settings::keep_line_endings(text, out))
}
