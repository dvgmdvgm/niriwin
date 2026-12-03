//! **The bar's style tokens and its five presets** (ADR 0008, `.scratch/bar-toolbox/`).
//!
//! A preset is a *starting set* of tokens, nothing more: `[bar] preset = "islands"` gives
//! every token the board's value, and any token written beside it in the file (or edited in
//! the configurator) overrides that one token. Choosing a preset again resets every token.
//!
//! The tokens are one table, [`TOKENS`]: the config reader, the surgical writer, the
//! configurator's rows and the parity test all walk it, so a token cannot exist in one
//! place and not another.
//!
//! **A** (`amber`) is the bar as it was before this file existed, token for token: a file
//! that names no preset draws exactly what it drew.

use crate::model::config::{mix, Palette};

/// The one board left of `design-source/canvas/bar-toolbox/` (the owner dropped B-E).
/// A file still naming `islands`, `glass`, `mono` or `rail` gets a diagnostic and Amber.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    /// A — Amber Native: today's opaque plank. The default.
    #[default]
    Amber,
}

pub const PRESETS: [Preset; 1] = [Preset::Amber];
pub const PRESET_WORDS: [&str; 1] = ["amber"];

impl Preset {
    pub fn word(self) -> &'static str {
        PRESET_WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<Preset> {
        let s = s.trim().to_ascii_lowercase();
        // A letter is accepted as well as the word: the board is named A.
        PRESETS.iter().copied().find(|p| p.word() == s || p.letter().eq_ignore_ascii_case(&s))
    }
    pub fn letter(self) -> &'static str {
        ["A"][self as usize]
    }
    /// The board's title, as the configurator's tile names it.
    pub fn title(self) -> &'static str {
        ["A — Amber Native"][self as usize]
    }
}

/// Where a colour token comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    /// The palette role of the same name (`[appearance]`).
    Palette,
    /// The accent of the palette made from the desktop picture - the existing
    /// "From wallpaper" mechanism, not a second one. Only meaningful for the accent.
    Wallpaper,
    Rgb(u32),
}

impl Tint {
    pub fn spelled(self) -> String {
        match self {
            Tint::Palette => "palette".into(),
            Tint::Wallpaper => "wallpaper".into(),
            Tint::Rgb(c) => format!("#{c:06X}"),
        }
    }
    pub fn parse(s: &str) -> Option<Tint> {
        match s.trim().to_ascii_lowercase().as_str() {
            "palette" => Some(Tint::Palette),
            "wallpaper" => Some(Tint::Wallpaper),
            other => crate::model::config::parse_rgb(other).map(Tint::Rgb),
        }
    }
    /// The colour, given the palette role it would fall back to and the wallpaper's accent
    /// (`None` before a picture was read: the palette's role then).
    pub fn resolve(self, role: u32, wallpaper: Option<u32>) -> u32 {
        match self {
            Tint::Palette => role,
            Tint::Wallpaper => wallpaper.unwrap_or(role),
            Tint::Rgb(c) => c,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Full width, edge to edge (A, C, D).
    Plank,
    /// One rounded bar, `inset` off the edges.
    Floating,
    /// One capsule per zone (B).
    Islands,
    /// One capsule per widget (E).
    Rail,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Solid,
    /// The system's acrylic backdrop (DWM). Falls back to [`Material::Solid`] of the same
    /// colours wherever the system cannot give it ([`effective_alpha`]).
    Acrylic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
}

/// How the active workspace's pill is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActiveMark {
    /// A thin accent stripe along the pill's foot that glides between pills (A).
    Stripe,
    /// The whole pill in the accent, its ink in the background colour (B, D, E).
    Fill,
    /// A lifted pill with a short accent bar under its centre (C).
    Underline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    /// Segoe UI Variable, the system's own.
    Ui,
    /// Cascadia Mono, falling back to Consolas (D).
    Mono,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icons {
    /// The system icon font's glyphs.
    Glyph,
    /// Words instead of glyphs: `vol 64%` (D).
    Text,
}

/// Every token. Numbers are whole logical pixels unless named otherwise; `0` in `padding`,
/// `gap` and `font_size` means "derived from the height", which is how A reproduces the
/// old bar at any height.
#[derive(Clone, Debug, PartialEq)]
pub struct BarStyle {
    pub shape: Shape,
    pub material: Material,
    /// The backdrop's opacity in percent (20-100). Only a translucent material uses it;
    /// a solid one is always 100.
    pub opacity: u32,
    pub theme: Theme,
    /// The corner radius of the bar or its capsules.
    pub radius: u32,
    /// The corner radius of a workspace pill and of every button.
    pub pill_radius: u32,
    /// The distance from the screen's edges for every shape but the plank.
    pub inset: u32,
    pub padding: u32,
    pub gap: u32,
    pub font: Font,
    pub font_size: u32,
    pub icons: Icons,
    /// A soft shadow under the capsules (B, E) and under every panel.
    pub shadow: bool,
    pub active: ActiveMark,
    /// Whether an inactive pill stands on the `surface` tone (A, E) or on nothing (B, C, D).
    pub inactive_fill: bool,
    /// The bottom hairline of a plank.
    pub hairline: bool,
    /// Every word the bar writes in lower case (D).
    pub lowercase: bool,
    pub background: Tint,
    pub foreground: Tint,
    pub accent: Tint,
    pub muted: Tint,
    pub surface: Tint,
}

impl Default for BarStyle {
    fn default() -> Self {
        preset(Preset::Amber, Theme::Dark)
    }
}

/// The height each board reserves, in logical pixels.
pub fn preset_height(p: Preset) -> f64 {
    match p {
        Preset::Amber => 32.0,
    }
}

/// **A preset's tokens**, read off its board. Amber has no light board, so `theme` is unused.
pub fn preset(p: Preset, _theme: Theme) -> BarStyle {
    let amber = BarStyle {
        shape: Shape::Plank,
        material: Material::Solid,
        opacity: 100,
        theme: Theme::Dark,
        radius: 0,
        pill_radius: 8,
        inset: 0,
        padding: 0,
        gap: 0,
        font: Font::Ui,
        font_size: 0,
        icons: Icons::Glyph,
        shadow: false,
        active: ActiveMark::Fill,
        inactive_fill: true,
        hairline: true,
        lowercase: false,
        background: Tint::Palette,
        foreground: Tint::Palette,
        accent: Tint::Palette,
        muted: Tint::Palette,
        surface: Tint::Palette,
    };
    match p {
        Preset::Amber => amber,
    }
}

/// **The colours the bar actually paints with**, resolved against the palette and the
/// wallpaper's accent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    pub background: u32,
    pub foreground: u32,
    pub accent: u32,
    /// Quiet ink: a label that is not where the user is, a unit, a "no data" dash.
    pub muted: u32,
    pub surface: u32,
    pub stroke: u32,
    /// Ink on the accent (an active pill or toggle filled with it).
    pub on_accent: u32,
}

impl BarStyle {
    pub fn colours(&self, pal: &Palette, wallpaper: Option<u32>) -> Colours {
        let background = self.background.resolve(pal.background, wallpaper);
        let foreground = self.foreground.resolve(pal.foreground, wallpaper);
        let accent = self.accent.resolve(pal.accent, wallpaper);
        // The palette's quiet ink is `secondary`, a tone; `muted` is a fill role there.
        let muted = self.muted.resolve(pal.secondary(), wallpaper);
        let surface = self.surface.resolve(pal.surface(), wallpaper);
        let stroke = match self.background {
            Tint::Palette => pal.stroke(),
            _ => mix(background, foreground, 0.10),
        };
        Colours { background, foreground, accent, muted, surface, stroke, on_accent: on(accent, background, foreground) }
    }
}

/// Whichever of the two inks reads better on `fill`.
pub fn on(fill: u32, a: u32, b: u32) -> u32 {
    use crate::model::settings::contrast_ratio;
    if contrast_ratio(fill, a) >= contrast_ratio(fill, b) { a } else { b }
}

/// **The backdrop's alpha this frame**: the token's opacity when the system really gives
/// this window its acrylic, and opaque otherwise - "the same colours, no errors and no
/// empty frames" on Windows 10 and wherever the backdrop is refused.
pub fn effective_alpha(style: &BarStyle, backdrop_available: bool) -> f32 {
    match style.material {
        Material::Acrylic if backdrop_available => style.opacity.clamp(20, 100) as f32 / 100.0,
        _ => 1.0,
    }
}

// ----------------------------------------------------------------------------- tokens

/// What kind of value a token holds - the configurator's control follows from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Choice(&'static [&'static str]),
    /// Whole number in `(min, max)`, with its unit.
    Whole(u32, u32, &'static str),
    Switch,
    Tint,
}

/// One token's value as text or flag - the shapes the config and the configurator share.
#[derive(Clone, Debug, PartialEq)]
pub enum TokenVal {
    Word(&'static str),
    Num(u32),
    Flag(bool),
    Tint(Tint),
}

impl TokenVal {
    /// The value as the TOML file spells it.
    pub fn spelled(&self) -> String {
        match self {
            TokenVal::Word(w) => format!("\"{w}\""),
            TokenVal::Num(n) => n.to_string(),
            TokenVal::Flag(b) => b.to_string(),
            TokenVal::Tint(t) => format!("\"{}\"", t.spelled()),
        }
    }
    /// The value as a control shows it.
    pub fn shown(&self) -> String {
        match self {
            TokenVal::Word(w) => (*w).into(),
            TokenVal::Num(n) => n.to_string(),
            TokenVal::Flag(b) => b.to_string(),
            TokenVal::Tint(t) => t.spelled(),
        }
    }
}

pub struct Token {
    /// The key inside `[bar]`.
    pub name: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub kind: TokenKind,
    pub get: fn(&BarStyle) -> TokenVal,
    /// `false` when the value is not one this token takes; the style is then untouched.
    pub set: fn(&mut BarStyle, &TokenVal) -> bool,
}

pub const SHAPES: [&str; 4] = ["plank", "floating", "islands", "rail"];
pub const MATERIALS: [&str; 2] = ["solid", "acrylic"];
pub const THEMES: [&str; 2] = ["dark", "light"];
pub const MARKS: [&str; 3] = ["stripe", "fill", "underline"];
pub const FONTS: [&str; 2] = ["ui", "mono"];
pub const ICON_STYLES: [&str; 2] = ["glyph", "text"];

fn word_of(v: &TokenVal, words: &[&'static str]) -> Option<usize> {
    let w = match v {
        TokenVal::Word(w) => *w,
        _ => return None,
    };
    words.iter().position(|x| x.eq_ignore_ascii_case(w))
}

fn num_of(v: &TokenVal, lo: u32, hi: u32) -> Option<u32> {
    match v {
        TokenVal::Num(n) if (lo..=hi).contains(n) => Some(*n),
        _ => None,
    }
}

fn flag_of(v: &TokenVal) -> Option<bool> {
    match v {
        TokenVal::Flag(b) => Some(*b),
        _ => None,
    }
}

fn tint_of(v: &TokenVal) -> Option<Tint> {
    match v {
        TokenVal::Tint(t) => Some(*t),
        TokenVal::Word(w) => Tint::parse(w),
        _ => None,
    }
}

macro_rules! choice {
    ($name:literal, $label:literal, $note:literal, $words:expr, $field:ident, [$($v:expr),*]) => {
        Token {
            name: $name,
            label: $label,
            note: $note,
            kind: TokenKind::Choice(&$words),
            get: |s| TokenVal::Word($words[[$($v),*].iter().position(|x| *x == s.$field).unwrap_or(0)]),
            set: |s, v| match word_of(v, &$words) {
                Some(i) => {
                    s.$field = [$($v),*][i];
                    true
                }
                None => false,
            },
        }
    };
}

macro_rules! whole {
    ($name:literal, $label:literal, $note:literal, $lo:expr, $hi:expr, $unit:literal, $field:ident) => {
        Token {
            name: $name,
            label: $label,
            note: $note,
            kind: TokenKind::Whole($lo, $hi, $unit),
            get: |s| TokenVal::Num(s.$field),
            set: |s, v| num_of(v, $lo, $hi).map(|n| s.$field = n).is_some(),
        }
    };
}

macro_rules! switch {
    ($name:literal, $label:literal, $note:literal, $field:ident) => {
        Token {
            name: $name,
            label: $label,
            note: $note,
            kind: TokenKind::Switch,
            get: |s| TokenVal::Flag(s.$field),
            set: |s, v| flag_of(v).map(|b| s.$field = b).is_some(),
        }
    };
}

macro_rules! tint {
    ($name:literal, $label:literal, $note:literal, $field:ident) => {
        Token {
            name: $name,
            label: $label,
            note: $note,
            kind: TokenKind::Tint,
            get: |s| TokenVal::Tint(s.$field),
            set: |s, v| tint_of(v).map(|t| s.$field = t).is_some(),
        }
    };
}

/// **Every style token**, in the order the configurator lists them.
pub const TOKENS: [Token; 22] = [
    choice!("shape", "Shape", "Plank edge to edge, one floating bar, a capsule per zone, or a capsule per widget.",
        SHAPES, shape, [Shape::Plank, Shape::Floating, Shape::Islands, Shape::Rail]),
    choice!("material", "Material", "Acrylic lets the system blur what is behind; where it cannot, the same colours are drawn opaque.",
        MATERIALS, material, [Material::Solid, Material::Acrylic]),
    whole!("opacity", "Bar opacity", "How much of the backdrop's colour covers the blur. A solid material is always opaque.", 20, 100, "%", opacity),
    choice!("theme", "Bar light or dark", "Glass ships a light palette as well; choosing it resets the colours below.",
        THEMES, theme, [Theme::Dark, Theme::Light]),
    whole!("radius", "Bar corner rounding", "The bar's own corners, or its capsules'.", 0, 24, "px", radius),
    whole!("pill-radius", "Pill rounding", "The corners of a workspace pill and of every button.", 0, 20, "px", pill_radius),
    whole!("inset", "Inset", "How far a floating shape stands off the screen's edges.", 0, 16, "px", inset),
    whole!("padding", "Padding", "Room inside each end of the bar or capsule. Zero derives it from the height.", 0, 24, "px", padding),
    whole!("gap", "Gap between widgets", "Room between two widgets. Zero derives it from the height.", 0, 24, "px", gap),
    choice!("font", "Font", "The system's own typeface, or a monospaced one.", FONTS, font, [Font::Ui, Font::Mono]),
    whole!("font-size", "Font size", "Zero derives it from the height.", 0, 24, "px", font_size),
    choice!("icons", "Icons", "Glyphs, or short words in their place.", ICON_STYLES, icons, [Icons::Glyph, Icons::Text]),
    switch!("shadow", "Shadow", "A soft shadow under the capsules and under every panel.", shadow),
    choice!("active", "Active workspace", "A stripe at the pill's foot, the whole pill in the accent, or a short bar under it.",
        MARKS, active, [ActiveMark::Stripe, ActiveMark::Fill, ActiveMark::Underline]),
    switch!("inactive-fill", "Fill inactive pills", "Every pill stands on the surface tone, not only the active one.", inactive_fill),
    switch!("hairline", "Hairline", "A one-pixel line along the plank's bottom edge.", hairline),
    switch!("lowercase", "Lower case", "Every word on the bar in lower case.", lowercase),
    tint!("background", "Background", "\"palette\", or #RRGGBB.", background),
    tint!("foreground", "Foreground", "\"palette\", or #RRGGBB.", foreground),
    tint!("accent", "Accent", "\"palette\", \"wallpaper\" (the desktop picture's accent), or #RRGGBB.", accent),
    tint!("muted", "Quiet ink", "Labels that are not where you are, units, the no-data dash. \"palette\", or #RRGGBB.", muted),
    tint!("surface", "Surface", "What pills, tiles and buttons stand on. \"palette\", or #RRGGBB.", surface),
];

pub fn token(name: &str) -> Option<&'static Token> {
    TOKENS.iter().find(|t| t.name == name)
}

/// A token's value read out of a TOML value's text form: a string, an integer or a bool.
pub fn read_token(t: &Token, style: &mut BarStyle, value: &toml_edit::Value) -> bool {
    let v = match (t.kind, value) {
        (TokenKind::Choice(words), toml_edit::Value::String(s)) => {
            match words.iter().find(|w| w.eq_ignore_ascii_case(s.value().trim())) {
                Some(w) => TokenVal::Word(w),
                None => return false,
            }
        }
        (TokenKind::Whole(..), toml_edit::Value::Integer(n)) => match u32::try_from(*n.value()) {
            Ok(n) => TokenVal::Num(n),
            Err(_) => return false,
        },
        (TokenKind::Switch, toml_edit::Value::Boolean(b)) => TokenVal::Flag(*b.value()),
        (TokenKind::Tint, toml_edit::Value::String(s)) => match Tint::parse(s.value()) {
            Some(t) => TokenVal::Tint(t),
            None => return false,
        },
        _ => return false,
    };
    (t.set)(style, &v)
}

/// A token's value from the text a control holds - a chosen word, a typed number, `true`.
pub fn token_from_text(t: &Token, text: &str) -> Option<TokenVal> {
    let text = text.trim();
    match t.kind {
        TokenKind::Choice(words) => words.iter().find(|w| w.eq_ignore_ascii_case(text)).map(|w| TokenVal::Word(w)),
        // A whole number and nothing else: `1.5` and `-1` are refused, not rounded.
        TokenKind::Whole(lo, hi, _) => text.parse::<u32>().ok().filter(|n| (lo..=hi).contains(n)).map(TokenVal::Num),
        TokenKind::Switch => text.parse::<bool>().ok().map(TokenVal::Flag),
        TokenKind::Tint => Tint::parse(text).map(TokenVal::Tint),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::settings::contrast_ratio;

    #[test]
    fn amber_is_the_bar_as_it_was() {
        let s = preset(Preset::Amber, Theme::Dark);
        assert_eq!(s, BarStyle::default());
        assert_eq!(s.shape, Shape::Plank);
        assert_eq!(effective_alpha(&s, true), 1.0);
        let pal = Palette::default();
        let c = s.colours(&pal, Some(0x12_34_56));
        assert_eq!(c.background, pal.background);
        assert_eq!(c.accent, pal.accent, "amber never takes the wallpaper's accent");
        assert_eq!(c.muted, pal.secondary());
        assert_eq!(c.surface, pal.surface());
        assert_eq!(c.stroke, pal.stroke());
    }

    #[test]
    fn every_token_round_trips_through_its_own_spelling() {
        for p in PRESETS {
            for theme in [Theme::Dark, Theme::Light] {
                let s = preset(p, theme);
                for t in &TOKENS {
                    let mut fresh = BarStyle::default();
                    let v = (t.get)(&s);
                    assert!(token_from_text(t, &v.shown()).is_some(), "{} spells {:?}", t.name, v);
                    assert!((t.set)(&mut fresh, &token_from_text(t, &v.shown()).unwrap()));
                    assert_eq!((t.get)(&fresh), v, "{} of {:?}", t.name, p);
                }
            }
        }
    }

    #[test]
    fn a_token_refuses_a_value_outside_its_range_and_keeps_its_own() {
        let mut s = BarStyle::default();
        let t = token("opacity").unwrap();
        assert!(!(t.set)(&mut s, &TokenVal::Num(5)));
        assert_eq!(s.opacity, 100);
        assert!(token_from_text(token("shape").unwrap(), "hexagon").is_none());
        assert!(token_from_text(token("accent").unwrap(), "#12345").is_none());
        assert_eq!(token_from_text(token("accent").unwrap(), "Wallpaper"), Some(TokenVal::Tint(Tint::Wallpaper)));
    }

    #[test]
    fn a_translucent_style_falls_back_to_opaque_without_the_system_backdrop() {
        let s = BarStyle { material: Material::Acrylic, opacity: 72, ..BarStyle::default() };
        assert!(effective_alpha(&s, true) < 1.0, "translucent where the backdrop exists");
        assert_eq!(effective_alpha(&s, false), 1.0, "opaque without it");
    }

    /// Quiet ink must read on every preset - over the opaque fallback and over a backdrop
    /// that is the theme's own acrylic base under the token's opacity.
    #[test]
    fn quiet_ink_keeps_four_and_a_half_to_one_on_every_preset() {
        let pal = Palette::default();
        for p in PRESETS {
            for theme in [Theme::Dark, Theme::Light] {
                let s = preset(p, theme);
                let c = s.colours(&pal, Some(pal.accent));
                // The acrylic's own tint, as `examples/backdrop_probe.rs` captured it on screen.
                let base = if s.theme == Theme::Light { 0xF3_F3_F3 } else { 0x45_44_4A };
                let a = effective_alpha(&s, true);
                let over = mix(base, c.background, a);
                for bg in [c.background, over] {
                    let r = contrast_ratio(c.muted, bg);
                    assert!(r >= 4.5, "{p:?}/{theme:?}: muted {:06X} on {bg:06X} is {r:.2}", c.muted);
                }
            }
        }
    }

    #[test]
    fn a_preset_is_named_by_word_or_by_its_boards_letter() {
        assert_eq!(Preset::parse(" Amber "), Some(Preset::Amber));
        assert_eq!(Preset::parse("a"), Some(Preset::Amber));
        assert_eq!(Preset::parse("islands"), None, "the dropped boards are gone");
        assert_eq!(Preset::parse("neon"), None);
        assert_eq!(preset_height(Preset::Amber), 32.0, "A keeps today's height");
    }
}
