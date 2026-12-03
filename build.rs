//! Compiles the program's Slint markup (`ui/*.slint`) into Rust at build time
//! (`configurator-port`, decision 10). `slint_build` emits the `rerun-if-changed` lines for
//! every `.slint` file it reads, so an edit to the markup rebuilds without touching anything.
//!
//! Element debug info - what the testing backend's `ElementHandle` search needs to find
//! anything - is compiled into dev and test builds only, never into the release exe.
//!
//! Each file is included by name (`$OUT_DIR/<stem>.rs`), not through `SLINT_INCLUDE_GENERATED`,
//! which holds only the file compiled last.
//!
//! The program icon (`assets/niriwin.ico`, drawn by `design-source/icon/make_icon.py`) goes
//! into the exe as resource 1: Explorer shows it on the file, the tray loads it by that id.
//! The `.res` is written here from the `.ico` and handed straight to the MSVC linker, so the
//! build needs no `rc.exe` and no extra crate.

use std::path::Path;

fn main() {
    let debug = std::env::var("PROFILE").as_deref() == Ok("debug");
    for file in ["ui/configurator.slint"] {
        let config = slint_build::CompilerConfiguration::new().with_debug_info(debug);
        slint_build::compile_with_config(file, config).unwrap_or_else(|e| panic!("{file} compiles: {e}"));
    }

    let ico = "assets/niriwin.ico";
    println!("cargo:rerun-if-changed={ico}");
    let res = Path::new(&std::env::var("OUT_DIR").unwrap()).join("niriwin.res");
    std::fs::write(&res, ico_to_res(&std::fs::read(ico).expect("assets/niriwin.ico is readable")))
        .expect("niriwin.res is writable");
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// One `.ico` file → a `.res` holding each image as `RT_ICON` (ids 1..n) and one
/// `RT_GROUP_ICON` named 1 that lists them - the layout `rc.exe` produces for `1 ICON "x.ico"`.
fn ico_to_res(ico: &[u8]) -> Vec<u8> {
    const RT_ICON: u16 = 3;
    const RT_GROUP_ICON: u16 = 14;
    let u16_at = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap());
    assert_eq!((u16_at(0), u16_at(2)), (0, 1), "assets/niriwin.ico is an icon file");

    let mut out = Vec::new();
    entry(&mut out, 0, 0, &[]); // a .res file opens with one empty resource
    let mut group = vec![0, 0, 1, 0];
    let count = u16_at(4);
    group.extend_from_slice(&count.to_le_bytes());
    for n in 0..count as usize {
        let dir = 6 + n * 16;
        let (size, offset) = (u32_at(dir + 8) as usize, u32_at(dir + 12) as usize);
        let id = n as u16 + 1;
        entry(&mut out, RT_ICON, id, &ico[offset..offset + size]);
        group.extend_from_slice(&ico[dir..dir + 12]); // width .. bytes-in-res, as in the .ico
        group.extend_from_slice(&id.to_le_bytes()); // the file offset becomes the image's id
    }
    entry(&mut out, RT_GROUP_ICON, 1, &group);
    out
}

/// One resource with an ordinal type and name: a 32-byte header, the data, DWORD padding.
fn entry(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    for ordinal in [kind, name] {
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
        out.extend_from_slice(&ordinal.to_le_bytes());
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    let flags: u16 = if kind == 0 { 0 } else { 0x1010 }; // MOVEABLE | DISCARDABLE
    out.extend_from_slice(&flags.to_le_bytes());
    let lang: u16 = if kind == 0 { 0 } else { 0x0409 }; // LANG_ENGLISH, SUBLANG_ENGLISH_US
    out.extend_from_slice(&lang.to_le_bytes());
    out.extend_from_slice(&[0; 8]); // Version, Characteristics
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(4), 0);
}
