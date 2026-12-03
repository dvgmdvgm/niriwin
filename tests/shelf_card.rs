//! **What an item reads as on its card** (`.scratch/shelf-panel/issues/04`): group and detail
//! line, decided from values only.

use std::path::PathBuf;

use niriwin::model::bar::{clean_link, clean_load, decode_text_sample, group_of, shelf_card, MediaBadge, ShelfGroup};
use niriwin::model::events::LoadItem;

fn files(names: &[&str]) -> LoadItem {
    LoadItem::Files(names.iter().map(PathBuf::from).collect(), 0, false)
}

#[test]
fn a_stack_of_images_is_media_and_one_card() {
    let c = shelf_card(1, &files(&["C:/a/one.PNG", "C:/a/two.jpg", "C:/a/three.svg"]));
    assert_eq!((c.group, c.detail.as_str()), (ShelfGroup::Media, "3 files"));
}

#[test]
fn video_audio_and_mixed_media_stacks_are_media_a_document_or_folder_is_files() {
    for name in ["a.mp4", "a.mkv", "a.mov", "a.avi", "a.webm", "a.wmv", "a.m4v", "a.mp3", "a.WAV", "a.flac", "a.ogg", "a.m4a", "a.aac", "a.opus", "a.wma"] {
        assert_eq!(shelf_card(1, &files(&[name])).group, ShelfGroup::Media, "{name}");
    }
    assert_eq!(shelf_card(1, &files(&["C:/a/x.png", "C:/a/y.mp3", "C:/a/z.mkv"])).group, ShelfGroup::Media);
    assert_eq!(shelf_card(1, &files(&["C:/a/x.mp3", "C:/a/doc.docx"])).group, ShelfGroup::Files);
    assert_eq!(shelf_card(1, &files(&["C:/a/folder"])).group, ShelfGroup::Files);
}

#[test]
fn a_mixed_stack_is_files() {
    let c = shelf_card(1, &files(&["C:/a/one.png", "C:/a/notes.txt"]));
    assert_eq!((c.group, c.detail.as_str()), (ShelfGroup::Files, "2 files"));
}

#[test]
fn a_single_file_carries_its_type() {
    let c = shelf_card(1, &files(&["C:/a/report.pdf"]));
    assert_eq!((c.group, c.detail.as_str()), (ShelfGroup::Files, "PDF"));
    assert_eq!(shelf_card(1, &files(&["C:/a/pic.webp"])).group, ShelfGroup::Media);
}

#[test]
fn a_single_file_carries_its_size_when_known() {
    let sized = |bytes| LoadItem::Files(vec![PathBuf::from("C:/a/report.pdf")], bytes, false);
    for (bytes, want) in [(0, "PDF"), (512, "PDF · 512 B"), (2048, "PDF · 2 KB"), (1_572_864, "PDF · 1.5 MB")] {
        assert_eq!(shelf_card(1, &sized(bytes)).detail, want, "{bytes}");
    }
}

#[test]
fn text_and_links() {
    let t = shelf_card(1, &LoadItem::Text("hello".into()));
    assert_eq!((t.group, t.detail.as_str()), (ShelfGroup::Text, "5 chars"));
    let l = shelf_card(1, &LoadItem::Link("https://www.example.com:8080/a?b#c".into()));
    assert_eq!((l.group, l.detail.as_str()), (ShelfGroup::Links, "example.com"));
}

#[test]
fn a_media_card_carries_its_badge_from_the_first_file() {
    let badge = |names: &[&str]| shelf_card(1, &files(names)).badge;
    assert_eq!(badge(&["C:/a/clip.MKV"]), MediaBadge::Video);
    assert_eq!(badge(&["C:/a/song.mp3", "C:/a/clip.mp4"]), MediaBadge::Audio, "a stack goes by its first file");
    assert_eq!(badge(&["C:/a/p.png"]), MediaBadge::None);
    assert_eq!(badge(&["C:/a/report.pdf"]), MediaBadge::None);
    assert_eq!(shelf_card(1, &LoadItem::Text("hi".into())).badge, MediaBadge::None);
}

#[test]
fn group_of_agrees_with_the_card() {
    for load in [
        files(&["C:/a/p.png"]),
        files(&["C:/a/r.pdf"]),
        LoadItem::Text("#f97316".into()),
        LoadItem::Text("https://a.b/c".into()),
        LoadItem::Text("let x = 1;".into()),
        LoadItem::Text("hello".into()),
        LoadItem::Link("https://a.b".into()),
    ] {
        assert_eq!(group_of(&load), shelf_card(1, &load).group, "{load:?}");
    }
}

#[test]
fn a_url_is_trimmed_only_when_the_cleaner_strips_something() {
    let kept = LoadItem::Text("  https://a.b/p?x=1 
".into());
    assert_eq!(clean_load(kept.clone()), kept, "byte for byte");
    assert_eq!(clean_load(LoadItem::Text(" https://a.b/p?utm_x=1 ".into())), LoadItem::Text("https://a.b/p".into()));
}

#[test]
fn a_url_needs_a_host_and_is_one_url() {
    for t in ["https://", "https:///x", "https://a,https://b", "http://?q=1"] {
        assert_eq!(shelf_card(1, &LoadItem::Text(t.into())).group, ShelfGroup::Text, "{t}");
    }
}

#[test]
fn an_extensionless_path_is_a_file_not_a_folder() {
    assert_eq!(shelf_card(1, &files(&["C:/a/Makefile"])).detail, "File");
}

#[test]
fn a_sample_decodes_by_its_byte_order_mark_or_as_utf8() {
    let d = |b: &[u8]| decode_text_sample(b);
    assert_eq!(d("héllo\nworld".as_bytes()).as_deref(), Some("héllo\nworld"));
    assert_eq!(d(b"\xEF\xBB\xBFhi").as_deref(), Some("hi"), "UTF-8 BOM is dropped");
    assert_eq!(d(b"\xFF\xFEh\x00i\x00").as_deref(), Some("hi"), "UTF-16 LE");
    assert_eq!(d(b"\xFE\xFF\x00h\x00i").as_deref(), Some("hi"), "UTF-16 BE");
}

#[test]
fn a_binary_or_undecodable_sample_is_none() {
    assert_eq!(decode_text_sample(b"ab\x00cd"), None, "a NUL byte");
    assert_eq!(decode_text_sample(b"ab\xFFcd"), None, "invalid UTF-8");
}

#[test]
fn a_sample_cut_mid_character_still_decodes() {
    let cut = &"aé".as_bytes()[..2]; // 'a' and half of 'é'
    assert_eq!(decode_text_sample(cut).as_deref(), Some("a"));
    assert_eq!(decode_text_sample(b"\xFF\xFEh\x00i").as_deref(), Some("h"), "half a UTF-16 unit");
}

#[test]
fn tracking_parameters_are_stripped_and_the_rest_is_kept_byte_for_byte() {
    for p in [
        "utm_source", "utm_medium", "fbclid", "gclid", "dclid", "gbraid", "wbraid", "msclkid", "mc_cid", "mc_eid",
        "igshid", "yclid", "_hsenc", "_hsmi", "ref_src",
    ] {
        assert_eq!(clean_link(&format!("https://a.b/p?x=%20Y&{p}=1&z=2")), "https://a.b/p?x=%20Y&z=2", "{p}");
    }
    assert_eq!(clean_link("https://a.b/p?fbclid=1&utm_x=2"), "https://a.b/p", "an emptied query drops its ?");
    assert_eq!(clean_link("https://a.b/p?utm_x=2#frag"), "https://a.b/p#frag", "the fragment stays");
    assert_eq!(clean_link("https://a.b/p?b=2&a=1&utm_x=2#f"), "https://a.b/p?b=2&a=1#f");
    for same in ["https://a.b/p?q=1", "https://a.b/p?", "https://a.b/p?a&&b=", "https://a.b/#utm_x=1"] {
        assert_eq!(clean_link(same), same);
    }
    let once = clean_link("https://a.b/?utm_x=1&k=v");
    assert_eq!(clean_link(&once), once, "idempotent");
}

#[test]
fn exactly_one_url_is_a_links_card_a_sentence_with_a_url_is_text() {
    let one = shelf_card(1, &LoadItem::Text("https://www.example.com/a?b=1".into()));
    assert_eq!((one.group, one.detail.as_str()), (ShelfGroup::Links, "example.com"));
    assert_eq!(shelf_card(1, &LoadItem::Text("http://x.y".into())).group, ShelfGroup::Links);
    assert_eq!(shelf_card(1, &LoadItem::Text("see https://x.y now".into())).group, ShelfGroup::Text);
    assert_eq!(shelf_card(1, &LoadItem::Text("https://x.y https://x.z".into())).group, ShelfGroup::Text);
    assert_eq!(shelf_card(1, &LoadItem::Text("ftp://x.y".into())).group, ShelfGroup::Text);
}

fn folders(names: &[&str]) -> LoadItem {
    LoadItem::Files(names.iter().map(PathBuf::from).collect(), 0, true)
}

#[test]
fn a_folder_reads_folder_and_an_extensionless_file_reads_file() {
    let c = shelf_card(1, &folders(&["C:/a/v1.2"]));
    assert_eq!((c.group, c.detail.as_str()), (ShelfGroup::Files, "Folder"));
    assert_eq!(shelf_card(1, &files(&["C:/a/Makefile"])).detail, "File");
}

#[test]
fn a_stack_of_images_with_a_folder_is_files() {
    let load = LoadItem::Files(vec!["C:/a/one.png".into(), "C:/a/pics.png".into()], 0, true);
    assert_eq!(shelf_card(1, &load).group, ShelfGroup::Files);
    assert_eq!(group_of(&load), ShelfGroup::Files);
}
