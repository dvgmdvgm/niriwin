# Configuration: Layout

```toml
[window]
default-width = "1/3"
width-cycle = ["1/3", "1/2", "2/3", "full"]
full-width-when-alone = false
corners = "round"
active-opacity = 100
inactive-opacity = 100

[layout]
gap = 8
margin = 8
center-focused-column = "never"
floating-width = 1280
floating-height = 800
stay-on-empty-workspace = true
open-on-pointer-monitor = false
overview-zoom = 50
overview-left-drag = "ours"
overview-shift-wheel = "focus"
overview-load-hold = "ring"
drag-thumbnail-scale = 0.4
```

The values above are the defaults.

## `[window]`

### `default-width`

The width a new window's column opens at, as a share of the strip:

- a preset: `"1/3"` (`"third"`), `"1/2"` (`"half"`), `"2/3"` (`"two-thirds"`), `"full"`;
- or any fraction up to 1: `"0.4"`, `"3/5"`, or the number `0.4`.

A fraction that is not a preset becomes a fixed width when the column is born. A [window rule](./Configuration-Window-Rules.md) can set a different width per program.

### `width-cycle`

The presets `width-wider` and `width-narrower` step through, in order. Only the four preset words are allowed, and `"full"` must be last; if it is missing, it is added and the log says so.

```toml
width-cycle = ["1/3", "1/2", "full"]
```

### `full-width-when-alone`

When `true`, the only column on a workspace fills the whole strip until a second column appears.

### `corners`

The corner shape Windows 11 draws on every window: `"round"`, `"small"` or `"square"`. A window rule can override it per program.

### `active-opacity`, `inactive-opacity`

How opaque windows are, in whole percent from 20 to 100: `active-opacity` for the focused window, `inactive-opacity` for every other window NiriWin manages. `100` (the default) leaves windows as they are; a value outside the range is clamped. A window rule can override either per program.

These two are the plain shell's (Amber). Every other [skin](./Configuration-Shell.md#skins) has its own pair, Glass and Shade seen through, Stickers and Showcase not: `active-opacity` and `inactive-opacity` in `[shell.<skin>]`. The settings window shows and changes the pair of the skin that is on.

## `[layout]`

### `gap`

Space between two columns, in logical pixels. A whole number of 0 or more.

### `margin`

Space kept clear around the strip, in logical pixels. One number for all sides, or per side:

```toml
margin = { left = 8, right = 8, top = 4, bottom = 8 }
```

Sides you leave out keep their default. The side margins are also how much of the neighbouring columns peeks in.

### `center-focused-column`

How the view scrolls when focus moves to another column:

- `"never"`: scroll only as far as needed to show the column;
- `"always"`: always centre it;
- `"on-overflow"`: centre it when it and the column you came from do not fit on screen together.

### `floating-width`, `floating-height`

The size a resizable window takes when it is floated, in logical pixels. Fixed-size windows keep their own size.

### `stay-on-empty-workspace`

When `true`, closing the last window of a workspace leaves you on it, as in niri. When `false`, you follow Windows to the window it activates next, which may be on another workspace.

### `open-on-pointer-monitor`

When `true`, a new window opens on the monitor the pointer is on - a program started from a menu on the second screen appears on the second screen. The window takes the foreground there. A window rule's `open-on-workspace-slot` without `open-on-output` also uses the pointer's monitor instead of the primary. When `false` (the default), it opens on the monitor that holds focus.

### `overview-zoom`

How small the [overview](./Overview.md) draws a workspace when it opens, in percent, 1 to 75.

### `overview-left-drag`, `overview-shift-wheel`, `overview-load-hold`

Switches between NiriWin's behaviour and niri's in the overview. See [Overview](./Overview.md#niri-compatibility-switches).

### `drag-thumbnail-scale`

The size of the thumbnail that follows the pointer while you drag a window by its title bar, as a share of the window, above 0 and up to 1. File only; not in the settings window.
