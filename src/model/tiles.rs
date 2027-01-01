//! **The tiles of quick settings**: which there are, which stand there and in what order. Pure.

/// One tile: its key in the file, its name, its glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub key: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
}

const fn tile(key: &'static str, name: &'static str, icon: &'static str) -> Tile {
    Tile { key, name, icon }
}

pub const TILES: [Tile; 12] = [
    tile("wifi", "Wi-Fi", "wifi"),
    tile("bluetooth", "Bluetooth", "bluetooth"),
    tile("night-light", "Night light", "bedtime"),
    tile("dnd", "Do not disturb", "notifications_off"),
    tile("power", "Power plan", "battery_full"),
    tile("keep-awake", "Keep awake", "coffee"),
    tile("game-mode", "Game mode", "gamepad"),
    tile("mic", "Microphone", "mic"),
    tile("screenshot", "Screenshot", "crop_free"),
    tile("project", "Second screen", "monitor"),
    tile("cast", "Cast", "cast"),
    tile("lock", "Lock", "lock"),
];

/// The tiles that stand there unless the file says.
const OWN: usize = 6;

pub fn find(key: &str) -> Option<Tile> {
    TILES.into_iter().find(|t| t.key.eq_ignore_ascii_case(key.trim()))
}

/// The keys of `list` that name a tile, each once.
pub fn known(list: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in list.into_iter().filter_map(|k| find(&k)) {
        if !out.iter().any(|k| k == t.key) {
            out.push(t.key.into());
        }
    }
    out
}

/// The tiles that stand there now.
pub fn of(file: Option<&[String]>) -> Vec<String> {
    file.map_or_else(|| TILES[..OWN].iter().map(|t| t.key.to_string()).collect(), <[String]>::to_vec)
}

/// `list` without `key`, or with it at the end.
pub fn flipped(list: &[String], key: &str) -> Vec<String> {
    let mut out = list.to_vec();
    match out.iter().position(|k| k == key) {
        Some(i) => {
            out.remove(i);
        }
        None => out.push(key.into()),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_keeps_what_is_known_once_and_in_order() {
        let list = known(["DND", "toaster", "wifi", "dnd"].map(String::from));
        assert_eq!(list, ["dnd", "wifi"]);
        assert_eq!(flipped(&list, "dnd"), ["wifi"]);
        assert_eq!(flipped(&list, "cast"), ["dnd", "wifi", "cast"]);
        assert_eq!(of(None).len(), OWN);
        assert!(of(Some(&[])).is_empty(), "none is an answer too");
    }
}
