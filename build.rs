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
//! The skins' shaders (`src/shell/skins/*.hlsl`) are compiled here into bytecode the exe carries, by
//! Windows' own `d3dcompiler_47.dll`: a shader that does not compile fails the build, and the
//! program needs neither the compiler nor the time it takes.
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

    shaders::compile_all(Path::new(&std::env::var("OUT_DIR").unwrap()));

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

mod shaders {
    use std::ffi::{c_char, c_void, CString};
    use std::path::Path;

    const DIR: &str = "src/shell/skins";
    /// Output, entry point, target.
    const ALL: [(&str, &str, &str); 6] = [
        ("vs_full", "vs_full", "vs_5_0"),
        ("ps_clear", "ps_clear", "ps_5_0"),
        ("ps_glass", "ps_matter", "ps_5_0"),
        ("ps_soften", "ps_soften", "ps_5_0"),
        ("ps_ring", "ps_ring", "ps_5_0"),
        ("ps_pane", "ps_pane", "ps_5_0"),
    ];

    /// An `ID3DBlob`: its virtual table is `IUnknown`'s three, then these two.
    #[repr(C)]
    struct Blob {
        vtbl: *const BlobVtbl,
    }
    #[repr(C)]
    struct BlobVtbl {
        unknown: [*const c_void; 3],
        pointer: unsafe extern "system" fn(*mut Blob) -> *const u8,
        size: unsafe extern "system" fn(*mut Blob) -> usize,
    }
    type D3DCompile = unsafe extern "system" fn(
        *const u8, usize, *const c_char, *const c_void, *const c_void, *const c_char, *const c_char, u32, u32, *mut *mut Blob, *mut *mut Blob,
    ) -> i32;

    extern "system" {
        fn LoadLibraryA(name: *const c_char) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *const c_void;
    }

    /// The bytes of a blob, which lives until the build script ends.
    unsafe fn bytes(b: *mut Blob) -> &'static [u8] {
        if b.is_null() {
            return &[];
        }
        std::slice::from_raw_parts(((*(*b).vtbl).pointer)(b), ((*(*b).vtbl).size)(b))
    }

    pub fn compile_all(out: &Path) {
        println!("cargo:rerun-if-changed={DIR}");
        let text = std::fs::read_to_string(format!("{DIR}/matter.hlsl")).expect("matter.hlsl is readable");
        let compile: D3DCompile = unsafe {
            let dll = LoadLibraryA(c"d3dcompiler_47.dll".as_ptr());
            let f = if dll.is_null() { std::ptr::null() } else { GetProcAddress(dll, c"D3DCompile".as_ptr()) };
            assert!(!f.is_null(), "d3dcompiler_47.dll is part of Windows 10 and 11");
            std::mem::transmute(f)
        };
        for (name, entry, target) in ALL {
            let source = format!("#line 1\n{text}");
            let (entry, target) = (CString::new(entry).unwrap(), CString::new(target).unwrap());
            let (mut code, mut errors) = (std::ptr::null_mut(), std::ptr::null_mut());
            // D3DCOMPILE_OPTIMIZATION_LEVEL3.
            let hr = unsafe {
                compile(source.as_ptr(), source.len(), c"matter.hlsl".as_ptr(), std::ptr::null(), std::ptr::null(), entry.as_ptr(), target.as_ptr(), 1 << 15, 0, &mut code, &mut errors)
            };
            let said = String::from_utf8_lossy(unsafe { bytes(errors) }).into_owned();
            assert!(hr >= 0, "{name}: {said}");
            for line in said.lines().filter(|l| l.contains("warning")) {
                println!("cargo:warning={name}: {line}");
            }
            std::fs::write(out.join(format!("{name}.cso")), unsafe { bytes(code) }).expect("the bytecode is writable");
        }
    }
}
