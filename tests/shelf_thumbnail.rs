//! The shell's thumbnail seam against the real shell: any existing file gets a picture (its
//! icon when no thumbnail can be made); a path that does not exist gets none.

use niriwin::shell::thumbnail::load;

#[test]
fn an_existing_file_gets_a_picture_and_a_missing_one_none() {
    let here = concat!(env!("CARGO_MANIFEST_DIR"), "\\Cargo.toml");
    let (w, h, rgba) = load(here, 200).expect("the shell draws a file's icon at least");
    assert!(w > 0 && h > 0 && rgba.len() == (w * h * 4) as usize);
    assert!(rgba.chunks_exact(4).any(|p| p[3] != 0), "not a blank picture");
    assert!(load(concat!(env!("CARGO_MANIFEST_DIR"), "\\no-such-file.xyz"), 200).is_none());
}
