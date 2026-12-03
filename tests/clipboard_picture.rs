//! A copied picture on disk: DIB -> `<hash>.png` -> DIB, dedup by content, sweep.

use niriwin::shell::picture;

/// A 2x2 bottom-up 24-bit DIB: rows padded to 8 bytes.
fn dib() -> Vec<u8> {
    let mut d = Vec::new();
    for v in [40u32, 2, 2, 1 | 24 << 16, 0, 16, 0, 0, 0, 0] {
        d.extend(v.to_le_bytes());
    }
    d.extend([1, 2, 3, 4, 5, 6, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0]);
    d
}

#[test]
fn a_dib_round_trips_through_its_hash_named_png_and_the_sweep_removes_it() {
    let path = picture::save(&dib()).expect("saved");
    assert!(picture::is_ours(&path));
    assert_eq!(picture::save(&dib()), Some(path.clone()), "same picture, same file");
    assert_eq!(picture::dib_of(&path), Some(dib()));
    picture::sweep(&[path.clone()]);
    assert!(path.exists(), "kept");
    picture::sweep(&[]);
    assert!(!path.exists(), "swept");
}

#[test]
fn a_header_that_overflows_or_points_past_the_data_is_refused() {
    let set = |at: usize, v: u32| {
        let mut d = dib();
        d[at..at + 4].copy_from_slice(&v.to_le_bytes());
        d
    };
    assert_eq!(picture::pixel_offset(&dib()).map(|(o, _)| o), Some(14 + 40));
    assert_eq!(picture::pixel_offset(&set(32, u32::MAX)), None, "colors * 4 overflows");
    assert_eq!(picture::pixel_offset(&set(0, u32::MAX)), None, "header size overflows");
    assert_eq!(picture::pixel_offset(&set(32, 1000)), None, "palette past the end");
    assert_eq!(picture::pixel_offset(&dib()[..39]), None, "no room for a header");
}
