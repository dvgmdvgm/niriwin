//! EDID bytes -> (make, model, serial), and Monitor keys over the connected set.
use super::geom::Rect;

/// (make, model, serial); serial is None when the panel carries neither string nor number.
pub type Parsed = (String, String, Option<String>);

/// A descriptor's text: bytes 5..18, up to the 0x0A terminator, trimmed.
fn text(d: &[u8]) -> String {
    let t = &d[5..18];
    let t = &t[..t.iter().position(|&c| c == 0x0A).unwrap_or(t.len())];
    String::from_utf8_lossy(t).trim().to_string()
}

/// None for a missing, truncated, header-less or bad-checksum block.
pub fn parse(b: &[u8]) -> Option<Parsed> {
    if b.len() < 128 || b[..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
        return None;
    }
    if b[..128].iter().fold(0u8, |s, &x| s.wrapping_add(x)) != 0 {
        return None;
    }
    let id = u16::from_be_bytes([b[8], b[9]]);
    let make: String = [id >> 10, id >> 5, id].iter().map(|l| (((l & 31) as u8) + b'@') as char).collect();
    let (mut model, mut serial) = (String::new(), None);
    for at in [54, 72, 90, 108] {
        let d = &b[at..at + 18];
        if d[..3] != [0, 0, 0] {
            continue;
        }
        match d[3] {
            0xFC => model = text(d),
            0xFF => serial = Some(text(d)).filter(|s| !s.is_empty()),
            _ => {}
        }
    }
    let numeric = u32::from_le_bytes([b[12], b[13], b[14], b[15]]);
    let serial = serial.or((numeric != 0).then(|| numeric.to_string()));
    Some((make, model, serial))
}

/// Raw EDID bytes (None = the shell could not read them) per monitor -> (its key, its label).
/// The label is the model, with ` · left` / ` · 2nd from left` behind it when the model repeats.
pub fn keys(m: &[(Option<Vec<u8>>, Rect)]) -> Vec<(Option<String>, Option<String>)> {
    let parsed: Vec<_> = m.iter().map(|(b, r)| (b.as_deref().and_then(parse), *r)).collect();
    assign(&parsed)
        .into_iter()
        .zip(&parsed)
        .map(|((key, word), (p, _))| {
            let label = p.as_ref().map(|(_, model, _)| match word {
                Some(w) => format!("{model} \u{00B7} {w}"),
                None => model.clone(),
            });
            (key, label)
        })
        .collect()
}

fn nth(i: usize) -> String {
    let s = match (i % 100, i % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    };
    format!("{i}{s} from left")
}

/// Per monitor: (key, configurator position word). One left->right, top->bottom ordering
/// serves both the `#N` ordinal and the word.
pub fn assign(m: &[(Option<Parsed>, Rect)]) -> Vec<(Option<String>, Option<String>)> {
    let mut order: Vec<usize> = (0..m.len()).collect();
    order.sort_by(|&a, &b| (m[a].1.x, m[a].1.y).partial_cmp(&(m[b].1.x, m[b].1.y)).unwrap());
    let mut out = vec![(None, None); m.len()];
    for &i in &order {
        let Some((make, model, serial)) = &m[i].0 else { continue };
        let same = |j: &usize| matches!(&m[*j].0, Some((a, b, _)) if a == make && b == model);
        let group: Vec<usize> = order.iter().copied().filter(same).collect();
        let pos = group.iter().position(|&j| j == i).unwrap();
        let name = format!("{make} {model}");
        let key = match serial {
            Some(s) => format!("{name} {s}"),
            None => {
                let n = 1 + group[..pos].iter().filter(|&&j| matches!(m[j].0, Some((_, _, None)))).count();
                format!("{name} #{n}")
            }
        };
        let word = match group.len() {
            1 => None,
            2 => Some(if pos == 0 { "left" } else { "right" }.to_string()),
            _ => Some(nth(pos + 1)),
        };
        out[i] = (Some(key), word);
    }
    out
}
