//! Which sounding audio session is "what is playing" when there is no media session service.

use niriwin::shell::sources::{pick_player, Sounding};

fn s(pid: u32, peak: f32, active_since: u64, named: bool) -> Sounding {
    Sounding { pid, peak, active_since, named }
}

/// A desktop-audio recorder (OBS) and a visualiser capture the whole mix through loopback
/// sessions open since they started, so their peak always equals the player's: the stream
/// that opened for the sound is the player.
#[test]
fn a_recorder_open_since_long_ago_loses_to_the_player_that_just_started() {
    let obs = s(9780, 0.25, 1_000, false);
    let browser = s(18388, 0.25, 90_000, true);
    assert_eq!(pick_player(&[obs, browser]), Some(18388));
    assert_eq!(pick_player(&[browser, obs]), Some(18388));
}

/// Seen for the first time together (at startup): the named session, which players set.
#[test]
fn sessions_first_seen_together_go_to_the_named_one() {
    assert_eq!(pick_player(&[s(1, 0.3, 5, false), s(2, 0.3, 5, true)]), Some(2));
}

#[test]
fn silence_is_nothing() {
    assert_eq!(pick_player(&[s(1, 0.0, 5, true)]), None);
}
