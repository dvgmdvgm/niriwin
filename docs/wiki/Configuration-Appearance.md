# Configuration: Appearance

```toml
[appearance]
background = "#100E0C"
foreground = "#C0C0C0"
accent = "#E0A020"
muted = "#708090"
alarm = "#E04848"
floating-ring = "#40A0E0"
sticky-ring = "#C060E0"
ring = 4
tab-strip = 24
follow-wallpaper = false
```

The values above are the defaults.

## The palette

Everything NiriWin draws (the bar, the focus ring, tab strips, the overview, the settings window) takes its colours from five roles.
Colours are `"#RRGGBB"`; no alpha, no colour names.

| Key | Used for |
|---|---|
| `background` | The page behind every card and column |
| `foreground` | Ordinary text and lines |
| `accent` | What is chosen right now: the focus ring, the active tab, the current workspace |
| `muted` | Present but not active: a sunken layer, an inactive tab |
| `alarm` | A state you did not ask for, such as NiriWin not hearing the keyboard |

Hover, pressed, border and secondary tones are derived from these five and have no keys of their own.
NiriWin does not follow the Windows light or dark theme.

Two more colours ring floating windows:

| Key | Used for |
|---|---|
| `floating-ring` | The focus ring around a floating window |
| `sticky-ring` | The focus ring around a sticky window |

The colours above are worn by the skins `amber` and `glass`; a [shell of its own](./Configuration-Shell.md#skins) has its own.

### `follow-wallpaper`

When `true`, NiriWin makes the five colours from your desktop picture, and again whenever the picture changes. Your own five colours are overwritten.

### Ready-made palettes

The settings window has presets that fill in all five roles. To use one in the file:

| Preset | background | foreground | accent | muted | alarm |
|---|---|---|---|---|---|
| Nord | `#2E3440` | `#D8DEE9` | `#88C0D0` | `#4C566A` | `#BF616A` |
| Gruvbox | `#282828` | `#EBDBB2` | `#FABD2F` | `#928374` | `#FB4934` |
| Catppuccin Mocha | `#1E1E2E` | `#CDD6F4` | `#CBA6F7` | `#6C7086` | `#F38BA8` |
| Tokyo Night | `#1A1B26` | `#C0CAF5` | `#7AA2F7` | `#565F89` | `#F7768E` |
| Solarized Light | `#FDF6E3` | `#657B83` | `#268BD2` | `#93A1A1` | `#DC322F` |

## Sizes

### `ring`

The thickness of the focus ring around the focused window, in logical pixels. `0` turns the ring off.

### `tab-strip`

The height reserved above a [tabbed column](./Tabs.md) for its tab strip, in logical pixels. `0` turns tab strips off.

## The bar

The [top bar](./Top-Bar.md), its height and every other edge of the shell are set in `[shell]`, see [Shell](./Configuration-Shell.md).

## Window corners

The corner shape of other programs' windows is `corners` in [Layout](./Configuration-Layout.md#corners).
