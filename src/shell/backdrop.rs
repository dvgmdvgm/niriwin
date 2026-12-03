//! **The bar's material** (ADR 0008, decision 7): the system's acrylic behind a translucent
//! style, asked of DWM once per window and never painted by our frame.
//!
//! The answer is whatever DWM says: on Windows 10 and builds before 22H2 the attribute is
//! unknown and the call fails, and the bar draws the same colours opaque
//! (`bar_style::effective_alpha`). The window is also told the style's theme, so the
//! backdrop's own tint follows the bar's palette rather than the Windows theme - which this
//! program never reads.

use windows::core::BOOL;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWM_SYSTEMBACKDROP_TYPE,
};
use windows::Win32::UI::Controls::MARGINS;

use crate::model::bar_style::{BarStyle, Material, Theme};

/// Asks for (or drops) the acrylic backdrop on `hwnd`; `true` only when the system took it.
pub fn apply(hwnd: HWND, style: &BarStyle) -> bool {
    let want = style.material == Material::Acrylic && allowed();
    unsafe {
        let dark = BOOL::from(style.theme == Theme::Dark);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark as *const _ as *const _,
            std::mem::size_of::<BOOL>() as u32,
        );
        let kind: DWM_SYSTEMBACKDROP_TYPE = if want { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_NONE };
        let ok = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &kind as *const _ as *const _,
            std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>() as u32,
        )
        .is_ok();
        // The system draws its backdrop only where the frame reaches into the client area.
        let m = if want && ok { MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 } } else { MARGINS::default() };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
        want && ok
    }
}

/// Whether this program asks DWM for a backdrop at all; see [`PROBED`].
fn allowed() -> bool {
    PROBED
}

/// **Off, by measurement** (live check, Windows 11 26200, 2026-11-16). DWM accepts the
/// attribute on a composed (`WS_EX_NOREDIRECTIONBITMAP`) window, but lays the acrylic *over*
/// the swap chain's content rather than under it: the light Glass bar, filled with `#F6F4FA`
/// at 100 %, came out `#888A` grey with its text dimmed (130 at 72 %, 127 at 50 %). The
/// first probe (`examples/backdrop_probe.rs`) read "detail lost" as blur; it was the cover.
/// So the translucent presets take the fallback the owner named for exactly this case - the
/// same colours, opaque - until a way to put the backdrop beneath DirectComposition content
/// is found. Flip only with a live check of the light Glass bar's contrast.
const PROBED: bool = false;
