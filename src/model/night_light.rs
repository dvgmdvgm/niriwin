//! **Windows Night Light's state value**, the CloudStore blob Settings itself writes
//! (`...\default$windows.data.bluelightreduction.bluelightreductionstate\...` "Data").
//! Pure: read whether it is on, and build the value that turns it on or off. Layout as
//! reverse-engineered by the `sem-reg` crate (its test vectors are ours too):
//!
//! ```text
//! 43 42 01 00 0a 02 01 00 2a 06 <secs> 2a 2b 0e <len> 43 42 01 | 00 [10 00] [d0 0a 02] c6 14 <filetime> 00 00 00 00
//! ```
//! `10 00` is "on", `d0 0a 02` "changed by hand"; `len` counts the bytes after `43 42 01`.
//! Windows reverts a value whose `secs` does not grow, so a write is always later than the last.

const HEAD: [u8; 10] = [0x43, 0x42, 0x01, 0x00, 0x0a, 0x02, 0x01, 0x00, 0x2a, 0x06];

fn vlq(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn read_vlq(b: &[u8]) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for (i, &x) in b.iter().enumerate().take(10) {
        v |= u64::from(x & 0x7f) << (7 * i);
        if x & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

/// The value's own clock (Unix seconds), 0 when it has none (never set).
pub fn stamp(blob: &[u8]) -> u64 {
    blob.strip_prefix(&HEAD[..]).and_then(read_vlq).map_or(0, |(v, _)| v)
}

/// Whether the value says Night Light is on.
pub fn is_on(blob: &[u8]) -> bool {
    let Some(rest) = blob.strip_prefix(&HEAD[..]) else { return false };
    let Some((_, n)) = read_vlq(rest) else { return false };
    let Some(rest) = rest[n..].strip_prefix(&[0x2a, 0x2b, 0x0e][..]) else { return false };
    let Some((_, n)) = read_vlq(rest) else { return false };
    rest[n..].starts_with(&[0x43, 0x42, 0x01, 0x00, 0x10, 0x00])
}

/// The value that sets Night Light `on`, stamped `secs` (Unix) and `filetime` (100 ns ticks).
pub fn blob(on: bool, manual: bool, secs: u64, filetime: u64) -> Vec<u8> {
    let mut body = vec![0x00];
    if on {
        body.extend([0x10, 0x00]);
    }
    if manual {
        body.extend([0xd0, 0x0a, 0x02]);
    }
    body.extend([0xc6, 0x14]);
    vlq(filetime, &mut body);
    body.extend([0, 0, 0, 0]);
    let mut out = HEAD.to_vec();
    vlq(secs, &mut out);
    out.extend([0x2a, 0x2b, 0x0e]);
    vlq(body.len() as u64, &mut out);
    out.extend([0x43, 0x42, 0x01]);
    out.extend(body);
    out
}
