//! **Two icon families, chosen once, and neither one shipped.**
//!
//! Windows 11 carries `Segoe Fluent Icons`; Windows 10 carries `Segoe MDL2 Assets`, its own
//! icon font, documented as part of version 2004 - exactly this program's floor
//! (`.scratch/niriwin-look/spec.md`, §10). There is no Windows-version branch anywhere below
//! this line: there is a second string constant, tried in order, once, at startup.
//!
//! * **The codepoint comes from the older, smaller font.** `Segoe Fluent Icons` documents
//!   171 points MDL2 does not have, so picking a Fluent-only point would be the one way to
//!   strand a Windows 10 user. Every point this program uses (measured by hand against both
//!   `cmap` tables, `.scratch/niriwin-look/research/13-mdl2.md`) exists in both.
//! * **Existence is asked of the font, not assumed from a table.** `FindFamilyName` says the
//!   family is installed; `HasCharacter` on one representative point (`ChevronDown`, the
//!   first row of that same measurement) says it can actually draw our inventory rather than
//!   being a stripped substitute. Neither call trusts the research's numbers at run time.
//! * **The font is never embedded, converted or installed.** Both names above are resolved
//!   against the system's own `IDWriteFontCollection`; nothing here reads or writes a font
//!   file, and the executable does not grow.
//! * **Both missing is a refusal, not a third branch.** There is no machine to verify a
//!   Windows-10-without-MDL2 install on, because that install is not old, it is broken - the
//!   same standing this program already takes on a missing D3D11 device
//!   ([`crate::shell::gpu::refuse_to_start`]). The message box and diagnostic file here are
//!   that function's shape, kept as a sibling rather than a shared call so this ticket does
//!   not have to touch `gpu.rs` for a two-line generalisation.
//!
//! **The branch is verified by eye**, because there is no Windows 10 machine in this loop:
//! `NIRIWIN_ICON_FONT` overrides the first name tried - not the registry, not the profile,
//! three lines - so a nonsense value exercises the fallback to MDL2 on any machine at hand.
//! The name that actually won is kept for the Program card's diagnostics (ticket `23`) to
//! print, via [`family`].

use std::path::Path;
use std::sync::OnceLock;

use windows::core::HSTRING;
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteFontCollection, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

/// Windows 11's icon font. Tried first unless overridden.
pub const FLUENT: &str = "Segoe Fluent Icons";
/// Windows 10's icon font, and the family the codepoints are chosen against (§10).
pub const MDL2: &str = "Segoe MDL2 Assets";

/// `ChevronDown`, the representative point the branch is verified with - present in both
/// families' `cmap` per `research/13-mdl2.md`, and the first row of that measurement.
const PROBE: u32 = 0xE70D;

/// Where the diagnostic goes when neither family can be had. A name of its own, not
/// [`crate::shell::gpu::FAILURE_FILE`], so the two refusals never overwrite each other's
/// evidence.
pub const FAILURE_FILE: &str = "icon-font-failure.txt";

/// The name that won, kept for [`family`]. Set once, from [`resolve`], before any surface
/// is drawn - reading it earlier is a bug in call order, not a case this module guards.
static WON: OnceLock<String> = OnceLock::new();

/// **The whole of the public surface most callers need.** The live family name, for the
/// Program card's diagnostics. Empty only if asked before [`resolve`] ran, which no shipped
/// code path does.
pub fn family() -> &'static str {
    WON.get().map(String::as_str).unwrap_or_default()
}

/// Try `NIRIWIN_ICON_FONT` (or [`FLUENT`] if unset) with a live [`PROBE`] check, then
/// [`MDL2`] the same way, and remember whichever wins. Called once, at startup.
pub fn resolve() -> Result<&'static str, String> {
    let first = std::env::var("NIRIWIN_ICON_FONT").unwrap_or_else(|_| FLUENT.to_string());
    let collection = system_fonts()?;
    let chosen = if carries_probe(&collection, &first) {
        first
    } else if carries_probe(&collection, MDL2) {
        MDL2.to_string()
    } else {
        return Err(format!(
            "neither \"{first}\" nor \"{MDL2}\" is installed with U+{PROBE:04X} \
             (ChevronDown) in its character map"
        ));
    };
    Ok(WON.get_or_init(|| chosen))
}

fn system_fonts() -> Result<IDWriteFontCollection, String> {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
            .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;
        let mut collection = None;
        factory
            .GetSystemFontCollection(&mut collection, false)
            .map_err(|e| format!("GetSystemFontCollection failed: {e}"))?;
        collection.ok_or_else(|| "GetSystemFontCollection returned no collection".into())
    }
}

/// Installed, and its first ordinary-weight font draws [`PROBE`]. Two calls beyond
/// `FindFamilyName`, both cheap and both local to one startup check - not a per-frame cost.
fn carries_probe(collection: &IDWriteFontCollection, name: &str) -> bool {
    unsafe {
        let wide = HSTRING::from(name);
        let mut index = 0u32;
        let mut exists = windows::core::BOOL::default();
        if collection
            .FindFamilyName(&wide, &mut index, &mut exists)
            .is_err()
            || !exists.as_bool()
        {
            return false;
        }
        let Ok(fam) = collection.GetFontFamily(index) else {
            return false;
        };
        let Ok(font) = fam.GetFirstMatchingFont(
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
        ) else {
            return false;
        };
        font.HasCharacter(PROBE).map(|b| b.as_bool()).unwrap_or(false)
    }
}

/// **Neither icon font is usable: say so, write it down, stop.** The same voice as
/// [`crate::shell::gpu::refuse_to_start`] - a message box, a diagnostic file in `.\data\`,
/// no degraded mode - for the reason named in this module's doc comment: both missing is a
/// broken Windows, not an old one, and there is no hand-drawn fallback for the furniture.
pub fn refuse_to_start(dir: &Path, reason: &str) -> ! {
    let text = format!(
        "NiriWin needs an icon glyph font and found neither.\r\n\
         Segoe Fluent Icons ships with Windows 11 and Segoe MDL2 Assets with Windows 10\r\n\
         version 2004 and later; both missing is a broken install, not an old Windows, and\r\n\
         this program draws no hand-made fallback for its own chevrons and checks.\r\n\r\n\
         reason: {reason}\r\n\
         NIRIWIN_ICON_FONT: {}\r\n\
         exe: {}\r\n",
        std::env::var("NIRIWIN_ICON_FONT").unwrap_or_else(|_| "<unset>".into()),
        std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "<unknown>".into()),
    );
    let path = dir.join(FAILURE_FILE);
    let _ = std::fs::write(&path, text.replace("\r\n", "\n"));

    let body: Vec<u16> = format!(
        "{text}\nWritten to {}\n\nNiriWin will now exit.",
        path.display()
    )
    .encode_utf16()
    .chain(std::iter::once(0))
    .collect();
    let title: Vec<u16> = "NiriWin - no icon font"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MessageBoxW(
            None,
            windows::core::PCWSTR(body.as_ptr()),
            windows::core::PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
    std::process::exit(3);
}
