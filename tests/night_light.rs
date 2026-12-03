//! Night Light's CloudStore value: read and built byte for byte (sem-reg's vectors).

use niriwin::model::night_light::{blob, is_on, stamp};

/// Schedule, off: sem-reg's own test vector.
const OFF: [u8; 38] = [
    0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01, 0x00, 0x2a, 0x06, 0xae, 0x81, 0xd2, 0xa9, 0x06, 0x2a, 0x2b, 0x0e, 0x10, 0x43,
    0x42, 0x01, 0x00, 0xc6, 0x14, 0xe6, 0xfd, 0x92, 0xd6, 0xa9, 0x91, 0x81, 0xed, 0x01, 0x00, 0x00, 0x00, 0x00,
];

fn filetime_of(b: &[u8]) -> u64 {
    b[25..34].iter().enumerate().map(|(i, x)| u64::from(x & 0x7f) << (7 * i)).sum()
}

#[test]
fn the_known_value_reads_off_and_is_rebuilt_exactly() {
    assert!(!is_on(&OFF));
    let secs = stamp(&OFF);
    assert!(secs > 1_600_000_000, "a 2020s Unix time: {secs}");
    assert_eq!(blob(false, false, secs, filetime_of(&OFF)), OFF);
}

#[test]
fn on_by_hand_is_43_bytes_and_reads_on() {
    let on = blob(true, true, 1_700_000_000, 133_000_000_000_000_000);
    assert_eq!(on.len(), 43);
    assert_eq!(on[18], 0x15, "21 body bytes");
    assert!(is_on(&on));
    assert_eq!(stamp(&on), 1_700_000_000);
    let off = blob(false, true, 1_700_000_002, 133_000_000_000_000_000);
    assert_eq!(off.len(), 41);
    assert!(!is_on(&off));
}

#[test]
fn a_value_never_set_reads_off_with_no_clock() {
    let empty = [0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01, 0x00, 0x2a, 0x2a, 0x00, 0x00, 0x00, 0x00];
    assert!(!is_on(&empty));
    assert_eq!(stamp(&empty), 0);
}
