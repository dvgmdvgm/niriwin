//! **Code on the shelf** (`.scratch/shelf-columns/issues/05`): a text that is clearly code files
//! under Code, and its card carries the colouring spans of its preview opening.

use niriwin::model::bar::{shelf_card, ShelfGroup};
use niriwin::model::code::{tokenize, Token::*};
use niriwin::model::events::LoadItem;

fn group(s: &str) -> ShelfGroup {
    shelf_card(1, &LoadItem::Text(s.into())).group
}

#[test]
fn clear_snippets_are_code() {
    for s in [
        ".a {\n  color: red;\n  margin: 0;\n}",
        "function add(a, b) {\n  return a + b;\n}",
        "fn main() {\n    println!(\"hi\");\n}",
        "def f(x):\n    return x * 2",
        "interface Foo {\n  id: number;\n  name: string;\n}",
        "font-size: 1rem;",
        "x => x + 1",
    ] {
        assert_eq!(group(s), ShelfGroup::Code, "{s}");
    }
}

#[test]
fn prose_and_doubt_stay_text() {
    for s in [
        "I went home; then I slept.",
        "(see the note below for details)",
        "apple, banana, cherry",
        "for example, this is just a sentence about things we did last week",
        "Done and dusted;",
        "Settings -> Display",
        "Tom && Jerry",
        "Note: buy milk;",
    ] {
        assert_eq!(group(s), ShelfGroup::Text, "{s}");
    }
}

#[test]
fn a_code_card_carries_spans_and_text_does_not() {
    let c = shelf_card(1, &LoadItem::Text("let x = 1;".into()));
    assert_eq!(c.code.iter().map(|s| s.text.as_str()).collect::<String>(), "let x = 1;");
    assert!(shelf_card(2, &LoadItem::Text("hello there".into())).code.is_empty());
}

#[test]
fn the_tokenizer_splits_kind_by_kind() {
    let got: Vec<_> = tokenize("let s = \"a\" + 42; // hi").into_iter().map(|s| (s.kind, s.text)).collect();
    let want = [
        (Keyword, "let"),
        (Plain, " s "),
        (Punctuation, "="),
        (Plain, " "),
        (Str, "\"a\""),
        (Plain, " "),
        (Punctuation, "+"),
        (Plain, " "),
        (Number, "42"),
        (Punctuation, ";"),
        (Plain, " "),
        (Comment, "// hi"),
    ];
    assert_eq!(got, want.map(|(k, t)| (k, t.to_string())));
}
