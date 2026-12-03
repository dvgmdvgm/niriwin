//! The EDID reader at its seam: **bytes in, Monitor key out** (monitor-identity, ticket 01).

use niriwin::model::edid::{assign, parse};
use niriwin::model::geom::Rect;

/// A valid 128-byte block: PNP id, model descriptor, optional serial descriptor, optional numeric serial.
fn block(pnp: &str, model: &str, serial: Option<&str>, numeric: u32) -> Vec<u8> {
    let mut b = vec![0u8; 128];
    b[1..7].fill(0xFF);
    let l: Vec<u16> = pnp.bytes().map(|c| (c - b'A' + 1) as u16).collect();
    let id = (l[0] << 10) | (l[1] << 5) | l[2];
    b[8] = (id >> 8) as u8;
    b[9] = id as u8;
    b[12..16].copy_from_slice(&numeric.to_le_bytes());
    let mut put = |at: usize, tag: u8, text: &str| {
        b[at + 3] = tag;
        let mut t = text.as_bytes().to_vec();
        t.push(0x0A);
        t.resize(13, b' ');
        b[at + 5..at + 18].copy_from_slice(&t);
    };
    put(54, 0xFC, model);
    if let Some(s) = serial {
        put(72, 0xFF, s);
    }
    let sum: u32 = b[..127].iter().map(|&x| x as u32).sum();
    b[127] = ((256 - sum % 256) % 256) as u8;
    b
}

fn p(b: &[u8]) -> Option<(String, String, Option<String>)> {
    parse(b)
}

#[test]
fn the_owners_twins_carry_their_serials() {
    let a = p(&block("SAM", "LC27G7xT", Some("H4ZN700188"), 0)).unwrap();
    let b = p(&block("SAM", "LC27G7xT", Some("H4ZNB02126"), 0)).unwrap();
    assert_eq!(a, ("SAM".into(), "LC27G7xT".into(), Some("H4ZN700188".into())));
    assert_eq!(b.2.as_deref(), Some("H4ZNB02126"));
    let keys = assign(&[
        (Some(a), Rect::new(0.0, 0.0, 2560.0, 1440.0)),
        (Some(b), Rect::new(2560.0, 0.0, 2560.0, 1440.0)),
    ]);
    assert_eq!(keys[0].0.as_deref(), Some("SAM LC27G7xT H4ZN700188"));
    assert_eq!(keys[1].0.as_deref(), Some("SAM LC27G7xT H4ZNB02126"));
    assert_eq!(keys[0].1.as_deref(), Some("left"));
    assert_eq!(keys[1].1.as_deref(), Some("right"));
}

#[test]
fn numeric_serial_is_the_fallback_and_neither_gives_none() {
    assert_eq!(p(&block("DEL", "U2410", None, 123456)).unwrap().2.as_deref(), Some("123456"));
    assert_eq!(p(&block("DEL", "U2410", None, 0)).unwrap().2, None);
}

#[test]
fn unreadable_blocks_give_none() {
    let ok = block("SAM", "X", Some("S"), 0);
    // the intact block is a real key, so a stub that always returns None fails here
    assert_eq!(p(&ok), Some(("SAM".into(), "X".into(), Some("S".into()))));
    assert!(p(&ok[..127]).is_none());
    let mut bad = ok.clone();
    bad[20] ^= 1;
    assert!(p(&bad).is_none());
    assert!(p(&[]).is_none());
}

fn serialless(x: f64, y: f64) -> (Option<(String, String, Option<String>)>, Rect) {
    (p(&block("SAM", "M", None, 0)), Rect::new(x, y, 100.0, 100.0))
}

#[test]
fn serialless_twins_are_numbered_left_to_right_top_to_bottom() {
    let k = assign(&[serialless(200.0, 0.0), serialless(0.0, 50.0), serialless(0.0, 0.0)]);
    assert_eq!(k[0].0.as_deref(), Some("SAM M #3"));
    assert_eq!(k[1].0.as_deref(), Some("SAM M #2"));
    assert_eq!(k[2].0.as_deref(), Some("SAM M #1"));
    assert_eq!(k[2].1.as_deref(), Some("1st from left"));
    assert_eq!(k[1].1.as_deref(), Some("2nd from left"));
    assert_eq!(k[0].1.as_deref(), Some("3rd from left"));
}

#[test]
fn a_different_model_is_numbered_apart_and_a_lone_model_has_no_word() {
    let k = assign(&[
        (p(&block("SAM", "M", None, 0)), Rect::new(0.0, 0.0, 10.0, 10.0)),
        (p(&block("SAM", "Z", None, 0)), Rect::new(10.0, 0.0, 10.0, 10.0)),
        (p(&block("SAM", "M", None, 0)), Rect::new(20.0, 0.0, 10.0, 10.0)),
        (None, Rect::new(30.0, 0.0, 10.0, 10.0)),
    ]);
    assert_eq!(k[0], (Some("SAM M #1".into()), Some("left".into())));
    assert_eq!(k[1], (Some("SAM Z #1".into()), None));
    assert_eq!(k[2], (Some("SAM M #2".into()), Some("right".into())));
    assert_eq!(k[3], (None, None));
}

#[test]
fn raw_edid_bytes_become_keys_and_a_failed_read_becomes_none() {
    let k = niriwin::model::edid::keys(&[
        (Some(block("SAM", "M", Some("S1"), 0)), Rect::new(0.0, 0.0, 10.0, 10.0)),
        (None, Rect::new(10.0, 0.0, 10.0, 10.0)),
        (Some(vec![1, 2, 3]), Rect::new(20.0, 0.0, 10.0, 10.0)),
    ]);
    let keys: Vec<_> = k.iter().map(|(key, _)| key.clone()).collect();
    assert_eq!(keys, vec![Some("SAM M S1".to_string()), None, None]);
    assert_eq!(k[0].1.as_deref(), Some("M"), "a lone model is labelled by the model alone");
    assert_eq!(k[1].1, None);
}

#[test]
fn twins_with_serials_are_labelled_by_model_and_position() {
    let at = |x: f64| Rect::new(x, 0.0, 2560.0, 1440.0);
    let k = niriwin::model::edid::keys(&[
        (Some(block("SAM", "LC27G7xT", Some("H4ZNB02126"), 0)), at(2560.0)),
        (Some(block("SAM", "LC27G7xT", Some("H4ZN700188"), 0)), at(0.0)),
    ]);
    assert_eq!(k[1].1.as_deref(), Some("LC27G7xT \u{00B7} left"));
    assert_eq!(k[0].1.as_deref(), Some("LC27G7xT \u{00B7} right"));
    assert_eq!(k[1].0.as_deref(), Some("SAM LC27G7xT H4ZN700188"));
}
