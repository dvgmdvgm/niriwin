//! **The shell's skins** (ADR 0019): what the same shell is made of. Amber is the plain shell as it
//! always was; Glass is the same shell as floating capsules that blur and bend whatever is under
//! them, on one grid, with one set of radii and a panel that grows out of the thing that opened it.
//! The five after them have an anatomy of their own (ADR 0020, [`Skin::own`]): each has its own bodies for
//! widgets and its own forms for drawers (`crate::shell::frame::look`). What stands where is the user's under
//! every one of them (ADR 0024): a skin never moves, adds or takes away a thing.
//!
//! Pure: which skin, what it does to the style tokens and the palette, how its drawers move, and
//! [`Life`] - what is still moving, so a skin at rest costs no frame. `crate::shell::skin` draws.

use crate::model::bar_style::{ActiveMark, BarStyle, Icons, Shape};
use crate::model::config::{mix, Palette};
use crate::model::drawers::Kind;
use crate::model::ease::{spring, Motion};
use crate::model::settings::contrast_ratio;
use crate::model::shell_config::{EdgeState, ShellSettings, Side, SIDES};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Skin {
    #[default]
    Amber,
    Glass,
    Notch,
    Drops,
    Showcase,
    Stickers,
    Shade,
}

pub const SKINS: [Skin; 7] = [Skin::Amber, Skin::Glass, Skin::Notch, Skin::Drops, Skin::Showcase, Skin::Stickers, Skin::Shade];
pub const SKIN_WORDS: [&str; 7] = ["amber", "glass", "notch", "drops", "showcase", "stickers", "shade"];

/// The grid a skin stands on, logical px: the air round a capsule, a panel's gap to its edge,
/// and the three radii (a capsule's is half its height).
pub const INSET: f32 = 4.0;
pub const GAP: f32 = 8.0;
pub const PANEL_RADIUS: f32 = 24.0;
pub const CARD_RADIUS: f32 = 14.0;

impl Skin {
    pub fn word(self) -> &'static str {
        SKIN_WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<Skin> {
        SKINS.into_iter().find(|k| k.word().eq_ignore_ascii_case(s.trim()))
    }
    pub fn title(self) -> &'static str {
        ["Amber", "Glass", "Notch", "Drops", "Showcase", "Stickers", "Shade"][self as usize]
    }
    /// The one after this, round to the first: what the `next-skin` action does.
    pub fn next(self) -> Skin {
        SKINS[(self as usize + 1) % SKINS.len()]
    }

    /// Whether it has an anatomy of its own: bodies for widgets and forms for drawers.
    pub fn own(self) -> bool {
        self as usize >= Skin::Notch as usize
    }

    /// Whether it dresses an empty desk: on a layer of its own over the wallpaper, under every window.
    pub fn stage(self) -> bool {
        matches!(self, Skin::Glass | Skin::Showcase | Skin::Shade)
    }

    /// How thick a band on `side` is while the user has not said, logical px; `None`: the bar preset's.
    pub fn band(self, side: Side) -> Option<f64> {
        let (flat, tall) = match self {
            Skin::Notch => (48.0, 56.0),
            Skin::Drops => (38.0, 52.0),
            Skin::Showcase => (52.0, 60.0),
            Skin::Stickers => (68.0, 72.0),
            Skin::Shade => (44.0, 52.0),
            Skin::Amber | Skin::Glass => return None,
        };
        Some(if matches!(side, Side::Top | Side::Bottom) { flat } else { tall })
    }

    /// **Where on a band `deep` logical px thick its bodies stand**: how far from the screen's edge, and how
    /// deep they are. They follow the thickness the user gave, down to a line of text and up to a quarter
    /// more than they are made for; past that they keep to the middle.
    pub fn lane(self, side: Side, deep: f64) -> (f64, f64) {
        let made = self.band(side).unwrap_or(deep);
        // Off the screen's edge, off the desktop, at the thickness it is made for.
        let (off, foot) = match self {
            Skin::Notch => (8.0, 8.0),
            Skin::Drops => (0.0, 4.0),
            Skin::Showcase => (8.0, 8.0),
            // With the hard shadow under them.
            Skin::Stickers => (8.0, 12.0),
            Skin::Shade => (7.0, 7.0),
            Skin::Amber | Skin::Glass => (0.0, 0.0),
        };
        let k = (deep / made).clamp(0.0, 1.0);
        let k = k * k;
        let high = (deep - (off + foot) * k).min((made - off - foot) * 1.25).max(0.0);
        // Drops hang from the edge whatever its thickness.
        let off = if self == Skin::Drops { 0.0 } else { off * k + (deep - (off + foot) * k - high) / 2.0 };
        (off, high)
    }

    /// How many programs its launcher shows at once, and in how many columns.
    pub fn launcher(self) -> (usize, usize) {
        match self {
            Skin::Notch => (7, 1),
            Skin::Drops => (6, 1),
            Skin::Showcase => (8, 4),
            Skin::Stickers => (12, 4),
            Skin::Shade => (12, 6),
            Skin::Amber | Skin::Glass => (7, 1),
        }
    }

    /// The windows' opacity it is made for, focused and not (whole percent): Glass is seen through, Shade
    /// keeps what is not in hand in the shade, paper and Showcase's solid tones are not seen through.
    pub fn opacity(self) -> (u8, u8) {
        match self {
            Skin::Glass => (100, 86),
            Skin::Notch => (100, 94),
            Skin::Drops => (100, 92),
            Skin::Shade => (100, 82),
            Skin::Amber | Skin::Showcase | Skin::Stickers => (100, 100),
        }
    }

    /// **The user's arrangement as this skin wears it** (ADR 0024): nothing of it moves. A band whose thickness
    /// was left to the skin has the skin's, and an empty desk is dressed where the skin has a dress for it.
    pub fn wear(self, s: &mut ShellSettings) {
        s.desk &= self.stage();
        for side in SIDES {
            let e = &mut s.edges[side as usize];
            if e.state == EdgeState::Band {
                e.thickness = e.thickness.or(self.band(side));
            }
        }
    }

    /// Whether it has a form of its own for the drawer `k`; the rest come out as the plain ones, on its body.
    pub fn forms(self, k: Kind) -> bool {
        self.own() && matches!(k, Kind::Dashboard | Kind::Launcher | Kind::Session | Kind::Osd | Kind::Notifications)
    }

    /// How its drawers come out and go back; `None`: the shell's own curves. Out on a spring that
    /// passes its mark once, back on one that does not.
    pub fn drawers(self) -> Option<(Motion, Motion)> {
        if self == Skin::Amber {
            return None;
        }
        Some((Motion { ms: 820.0, curve: spring(0.74) }, Motion { ms: 420.0, curve: spring(1.0) }))
    }

    /// The style tokens under this skin: what the shader draws itself (the band, its hairline, the
    /// pills' fill) is switched off, the sizes stay the user's.
    pub fn dress(self, style: &BarStyle) -> BarStyle {
        if self == Skin::Amber {
            return style.clone();
        }
        BarStyle {
            shape: Shape::Plank,
            hairline: false,
            inactive_fill: false,
            shadow: false,
            icons: Icons::Glyph,
            font: if self == Skin::Stickers { crate::model::bar_style::Font::Mono } else { style.font },
            pill_radius: CARD_RADIUS as u32,
            active: ActiveMark::Fill,
            ..style.clone()
        }
    }

    /// The palette under this skin: its own ground and ink. The accent and the alarm stay the user's,
    /// moved only as far as it takes to be read there.
    pub fn palette(self, p: &Palette) -> Palette {
        let (background, foreground, muted) = match self {
            Skin::Amber => return *p,
            Skin::Glass => (0x16_18_1D, 0xF5_F6_F8, 0x4A_4E_58),
            _ => {
                let c = self.colours();
                return Palette { background: c.ground, foreground: c.ink, muted: mix(c.ground, c.ink, 0.28), accent: c.accent, alarm: 0xFF_8A_80 };
            }
        };
        let read = |c: u32| readable(c, background, foreground, 3.6);
        Palette { background, foreground, muted, accent: read(p.accent), alarm: read(p.alarm) }
    }

    /// [`Skin::palette`] for the settings window, which writes in its ground on the accent: an accent as pale
    /// as the paper is taken toward the ink until that reads.
    pub fn window_palette(self, p: &Palette) -> Palette {
        let w = self.palette(p);
        if !self.own() {
            return w;
        }
        Palette { accent: readable(w.accent, w.background, w.foreground, 4.5), ..w }
    }
}

/// The colours a skin of its own is painted in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Own {
    pub ground: u32,
    pub ink: u32,
    /// Quiet ink.
    pub dim: u32,
    pub accent: u32,
    /// Ink on the accent.
    pub on: u32,
    /// A second colour, for the one thing that is not the accent's; and round a floating window.
    pub second: u32,
    /// Round a sticky one.
    pub third: u32,
}

impl Skin {
    pub fn colours(self) -> Own {
        let own = |ground, ink, dim, accent, on, second, third| Own { ground, ink, dim, accent, on, second, third };
        match self {
            Skin::Notch => own(0x0E_13_0C, 0xED_F2_E0, 0xA9_B3_9A, 0xC3_D9_77, 0x1B_22_10, 0xFF_C2_5C, 0x7F_D9_C8),
            Skin::Drops => own(0x25_22_2F, 0xEC_E9_F7, 0xA9_A4_C0, 0xC9_C5_FF, 0x25_22_2F, 0xFF_9E_C4, 0x9C_E6_D6),
            Skin::Showcase => own(0x1F_10_12, 0xFF_E9_E4, 0xD9_AA_A6, 0xFF_B3_AC, 0x4A_15_19, 0xFF_DF_B3, 0xD5_BE_FF),
            Skin::Stickers => own(0xF6_E8_DD, 0x1B_13_0D, 0x75_62_56, 0xF0_A2_7A, 0x1B_13_0D, 0x8F_B2_EE, 0xBF_D0_8A),
            _ => own(0x0A_26_3C, 0xF0_F7_FF, 0xB6_D0_E2, 0xA8_D5_FF, 0x07_26_3C, 0xFF_DC_AE, 0xB8_F0_CC),
        }
    }
}

/// `c` moved toward `ink` until it stands off `ground` by `ratio`.
pub fn readable(c: u32, ground: u32, ink: u32, ratio: f64) -> u32 {
    (0..=20).map(|i| mix(c, ink, i as f32 / 20.0)).find(|x| contrast_ratio(*x, ground) >= ratio).unwrap_or(ink)
}

/// How long a skin takes to arrive when it is chosen.
pub const BIRTH_MS: f64 = 900.0;

/// **What of one monitor's skin has not come to rest**: its arrival. While [`Life::moving`] is false the
/// last frame stands: the shell keeps its zero presents at rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Life {
    born: f64,
    /// Reduced motion: nothing arrives.
    pub still: bool,
}

impl Default for Life {
    fn default() -> Life {
        Life { born: f64::NEG_INFINITY, still: false }
    }
}

impl Life {
    /// The skin was just chosen (or the shell just came up).
    pub fn birth(&mut self, now: f64) {
        if !self.still {
            self.born = now;
        }
    }

    /// 0 just chosen .. 1 all there.
    pub fn born(&self, now: f64) -> f32 {
        ((now - self.born) / BIRTH_MS).clamp(0.0, 1.0) as f32
    }

    pub fn moving(&self, now: f64) -> bool {
        now - self.born < BIRTH_MS
    }
}
