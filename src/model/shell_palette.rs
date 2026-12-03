//! **One palette** (ADR 0011, unified-shell Model → One palette): one token set colours the whole
//! shell: the preset's (today's tokens; a token written beside it still wins). Icons and fonts are
//! tokens too. Pure.

use crate::model::bar_style::Font;
use crate::model::config::Config;
use crate::model::material;
use crate::model::shell_config::resolve as settings;

pub const SEGOE: &str = "Segoe UI Variable Text";
pub const SEGOE_MONO: &str = "Cascadia Mono";
pub const MATERIAL_SYMBOLS: &str = "Material Symbols Rounded";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IconSet {
    Segoe,
    MaterialSymbols,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tokens {
    pub background: u32,
    pub foreground: u32,
    pub accent: u32,
    pub surface: u32,
    pub stroke: u32,
    pub on_accent: u32,
    /// Quiet ink: a label that is not the point.
    pub quiet: u32,
    /// The sunken layer's tone.
    pub muted: u32,
    /// The state the user did not ask for.
    pub alarm: u32,
    pub icons: IconSet,
    pub font: &'static str,
}

impl Tokens {
    /// The widget painters' colour roles: the quiet ink is `muted` there.
    pub fn colours(&self) -> crate::model::bar_style::Colours {
        crate::model::bar_style::Colours {
            background: self.background,
            foreground: self.foreground,
            accent: self.accent,
            muted: self.quiet,
            surface: self.surface,
            stroke: self.stroke,
            on_accent: self.on_accent,
        }
    }
}

/// The shell's tokens. `wallpaper` is the wallpaper's colour, what a preset token asking for it takes.
pub fn resolve(cfg: &Config, wallpaper: Option<u32>) -> Tokens {
    let s = settings(cfg);
    let c = s.tokens.colours(&cfg.palette, wallpaper);
    Tokens {
        background: c.background,
        foreground: c.foreground,
        accent: c.accent,
        surface: c.surface,
        stroke: c.stroke,
        on_accent: c.on_accent,
        quiet: c.muted,
        muted: cfg.palette.muted,
        alarm: cfg.palette.alarm,
        icons: IconSet::Segoe,
        font: if s.tokens.font == Font::Mono { SEGOE_MONO } else { SEGOE },
    }
}

/// The drawers' colour roles in a scheme's tokens (the drawers' painters still read a role table).
pub fn of_scheme(k: &material::Scheme) -> Tokens {
    Tokens {
        background: k.surface,
        foreground: k.on_surface,
        accent: k.primary,
        surface: k.surface_container,
        stroke: k.outline_variant,
        on_accent: k.on_primary,
        quiet: k.on_surface_variant,
        muted: k.outline,
        alarm: k.error,
        icons: IconSet::Segoe,
        font: SEGOE,
    }
}
