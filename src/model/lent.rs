//! **A clipboard history that is another program's** (ADR 0028): Rustauncher writes its own as lines of JSON, and
//! while it runs the shelf shows that one. Pure: the file's text in, the entries out, newest first.

use crate::model::weather::Json;

/// Set in the id of a shelf item that stands for an entry of the other program; the rest is the entry's own id,
/// so it is the same item each time the file is read, and never one of ours.
pub const LENT: u64 = 1 << 63;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Text(String),
    Files(Vec<String>),
    /// The name of a picture in the history's own folder.
    Picture(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub id: u64,
    /// When it was last copied, Unix seconds.
    pub time: i64,
    pub pinned: bool,
    pub what: What,
}

/// The entries of `history.jsonl`, the last copied first. The last line about an entry counts; one that cannot be
/// read (torn by a crash, or still being written) is as if it were not there.
pub fn read(text: &str) -> Vec<Clip> {
    let mut out: Vec<Clip> = Vec::new();
    for line in text.lines() {
        let Some(j) = Json::parse(line) else { continue };
        let Some(id) = j.get("id").and_then(Json::num).filter(|n| *n >= 1.0).map(|n| n as u64) else { continue };
        out.retain(|c| c.id != id);
        let yes = |k: &str| matches!(j.get(k), Some(Json::Yes));
        let word = |k: &str| j.get(k).and_then(Json::str).unwrap_or_default();
        if yes("gone") {
            continue;
        }
        let what = match word("kind") {
            "files" => What::Files(word("text").lines().map(String::from).collect()),
            // A name in that folder and nothing else: the file is asked for by it.
            "image" if !word("image").is_empty() && !word("image").contains(['/', '\\', ':']) => What::Picture(word("image").to_string()),
            "image" => continue,
            _ => What::Text(word("text").to_string()),
        };
        if matches!(&what, What::Text(t) if t.trim().is_empty()) || matches!(&what, What::Files(f) if f.is_empty()) {
            continue;
        }
        out.insert(0, Clip { id, time: j.get("time").and_then(Json::num).unwrap_or(0.0) as i64, pinned: yes("pinned"), what });
    }
    // A pin or a text read off a picture is one more line too, and moves nothing.
    out.sort_by_key(|c| std::cmp::Reverse(c.time));
    out
}

/// **The `most` of them the shelf shows**: the pinned first, as the other program has them, then the newest. And
/// how many of those come before what was copied here while the other was away (`since`).
pub fn shown(mut clips: Vec<Clip>, most: usize, since: i64) -> (Vec<Clip>, usize) {
    clips.sort_by_key(|c| !c.pinned);
    clips.truncate(most);
    let lead = clips.iter().take_while(|c| c.pinned || c.time >= since).count();
    (clips, lead)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = concat!(
        r#"{"id":1,"time":100,"kind":"text","text":"one\nline \"two\" \\ \u0001","app":"a.exe"}"#, "\n",
        r#"{"id":2,"time":110,"kind":"files","text":"C:\\a b.txt\nD:\\два.png","app":""}"#, "\n",
        r#"{"id":3,"time":120,"kind":"image","text":"","image":"00ff.png","size":[4,2],"app":""}"#, "\n",
        r#"{"id":4,"time":130,"kind":"link","text":"https://a.b/c","app":""}"#, "\n",
        r#"{"id":4,"time":130,"kind":"link","text":"","app":"","gone":true}"#, "\n",
        r#"{"id":1,"time":100,"kind":"text","text":"one","app":"a.exe","pinned":true}"#, "\n",
        r#"{"id":5,"time":140,"kind":"image","text":"","image":"..\\..\\x.png","app":""}"#, "\n",
        r#"{"id":6,"ti"#,
    );

    #[test]
    fn the_last_word_on_an_entry_counts_and_a_torn_line_does_not() {
        let c = read(FILE);
        assert_eq!(c.iter().map(|c| (c.id, c.pinned)).collect::<Vec<_>>(), [(3, false), (2, false), (1, true)], "a pin moves nothing");
        assert_eq!(c[0].what, What::Picture("00ff.png".into()));
        assert_eq!(c[1].what, What::Files(vec!["C:\\a b.txt".into(), "D:\\два.png".into()]));
        assert_eq!(c[2].what, What::Text("one".into()));
        assert_eq!(read(FILE.lines().next().unwrap())[0].what, What::Text("one\nline \"two\" \\ \u{1}".into()));
    }

    #[test]
    fn the_pinned_come_first_and_what_is_new_is_told_from_what_was_there() {
        let (c, lead) = shown(read(FILE), 2, 115);
        assert_eq!((c.iter().map(|c| c.id).collect::<Vec<_>>(), lead), (vec![1, 3], 2));
        assert_eq!(shown(read(FILE), 25, 200).1, 1, "nothing is new: after the pinned");
    }
}
