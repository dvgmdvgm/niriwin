# Configuration: Shell

The shell is everything NiriWin draws along the screen edges: the bands, the rims, and the drawers that grow out of them. There is one shell and one look (Amber); there are no layouts.
One section, `[shell]`, holds all of it. A file is written in this form; the old `[bar]` and `[frame]` sections are only read (see [Old files](#old-files)).

```toml
[shell]
scale = 1.0
dashboard = true           # a drawer's switch
dashboard-edge = "top"     # the edge it comes out of
dashboard-zone = "center"  # and where on that edge: left | center | right

[shell.top]
state = "band"             # off | rim | band
thickness = 32             # logical pixels, 0 to 120; absent: the style's own
widgets = [
  { kind = "workspaces", zone = "left", workspaces = 5 },
  { kind = "clock", zone = "right", look = { active = "fill" } },
]

[shell.tokens]
preset = "amber"
```

## Default and Reset

The default shell is the top edge as a band with the default widgets, the other edges off, no fixed drawers. **Reset** in the settings window returns the shell to it.
There are no layouts. An old file's `kind` (`bar`, `frame`, `custom`), `style` and `[shell.layouts.*]` are read once into the one form and never written back (see [Old files](#old-files)).

## Edges

Four tables, `[shell.top]`, `[shell.left]`, `[shell.right]`, `[shell.bottom]` (lower case).

| Key | Values | Meaning |
|---|---|---|
| `state` | `off`, `rim`, `band` | `off`: nothing there. `rim`: a thin strip, no widgets, 10 px unless `thickness` says. `band`: a strip with widgets. |
| `thickness` | 0 to 120 | The edge's thickness in logical pixels. Absent: a rim is 10, the top band is the style's bar height. |
| `widgets` | a list | The widgets on this edge, in order. Absent: the default widgets for that edge. |

"No top bar" is `[shell.top] state = "off"`.
Widgets are laid out horizontally on the top and bottom, vertically on the left and right.
Widgets that do not fit their zone are dropped from the end of the zone into a **+N** pill, which opens a drawer with the hidden ones.

## Widgets

A widget is one entry of an edge's list: an instance, so two Workspaces widgets on two edges are configured independently.

| Key | Meaning |
|---|---|
| `kind` | Required. `workspaces`, `floats`, `layer`, `deaf`, `shelf`, `clock`, `media`, `sysmon`, `keyboard`, `quick-settings`, `actions`, `power`, `custom`, `logo`, `title`, `tray`, `status` |
| `zone` | `left`, `center`, `right` (default `right`) |
| `enabled` | `false` keeps the entry but does not draw it |
| `monitors` | `all`, `primary`, or monitor names |
| `open` | `hover` or `click`: when the widget's panel opens. Absent: the kind's own (the tray on hover, the others on click). |
| `look` | The widget's own style tokens, see below |
| `workspaces` | `workspaces` kind only: how many workspaces its pill shows, 1 to 10 (default 5) |
| `tray-mode` | `tray` kind only: `all`, `pinned` or `chosen` |
| `left`, `right`, `middle`, `wheel-up`, `wheel-down` | An action bound to that input; `""` unbinds it |
| `label`, `icon`, `command` | `custom` kind: the button's text, glyph and command line |

A kind's own setting on a widget of another kind is reported in the log, never silently kept.

### Overrides: `look`

A widget's look is the shell's style tokens (`[shell.tokens]`, the preset already folded in) with the widget's `look` on top.
Only these tokens may be overridden:

| Token | Values |
|---|---|
| `active` | `stripe`, `fill`, `underline` |
| `inactive-fill` | `true` / `false` |
| `pill-radius` | 0 to 20 |
| `font` | `ui`, `mono` |
| `font-size` | 0 to 24 |
| `icons` | `glyph`, `text` |
| `lowercase` | `true` / `false` |
| `foreground`, `accent`, `muted` | a colour |

Everything else stays the shell's, because it belongs to the band, not to one widget: `shape`, `material`, `opacity`, `theme`, `padding`, `gap`, `height`, the background and the surface.
A name outside the list, or a value of the wrong kind, is reported in the log and left out.
Resetting a widget in the settings window removes its `look`; "reset widgets" does that for every widget.

## Style tokens: `[shell.tokens]`

`preset` (`amber`, the only one) is the starting set; any token written next to it overrides it.
The tokens are the ones of the [Top Bar](./Top-Bar.md#style).
The preset is read wherever it stands in the table.

## The shell's own settings

These keys sit directly in `[shell]`:

| Key | Meaning |
|---|---|
| `rounding`, `smoothing` | The corner radius and smoothing of the shell's drawers and bands |
| `scale` | Every size of the shell, times the monitor's DPI (0.5 to 2) |
| `win-opens-launcher`, `dangerous-actions`, `hide-taskbar` | Behaviour switches |
| `brightness-schedule`, `brightness-auto` | Brightness by time of day |
| `tray-pinned`, `tray-hidden` | The tray's pinned and hidden icons (executable names, lower case) |

## Drawers

Each drawer has a switch and an edge: `<drawer> = true` and `<drawer>-edge = "top"`.
Drawers: `dashboard` (top), `launcher` (bottom), `session` (right), `osd` (right), `notifications` (right), `utilities` (bottom); the edge is where it comes out unless the file says.
A drawer also has a zone on its edge: `<drawer>-zone = "left" | "center" | "right"` (default `center`, so Utilities and Notifications are centred). A drawer a widget opens aligns to that widget instead.
By default no drawer is fixed: only a `true` in the file (or placing it on the monitor mock in the settings window) turns one on.

The dashboard's own settings:

| Key | Meaning |
|---|---|
| `dashboard-units` | `metric` or `imperial` |
| `dashboard-weather-location` | Empty: found automatically |
| `dashboard-avatar` | Empty: the Windows account picture |
| `dashboard-workspaces` | How many workspaces the dashboard's pill shows |

## Animation scale

The one animation scale is `[animations] scale` (default 1.0; 0 is no motion), see [Animations](./Configuration-Animations.md).

## Old files

`[bar]` and `[frame]` are still read, and a save writes the new form. `[shell] kind`, `[shell] style`, `[shell.layouts.<kind>]`, a widget's `variant` and the Frame look's keys (`transparency`, `opacity`, `scheme-source`, `variant`, `mode`) are read and dropped; a file that names a kind and sets no shell keys of its own gets that kind's old edges, widgets and drawer switches once. A key of the new form wins over the old one, wherever the file writes it.

| Old key | Read as |
|---|---|
| `[bar] enabled = false` | `[shell.top] state = "off"` |
| `[bar] height` | `[shell.top] thickness` |
| `[bar] preset` and the tokens | `[shell.tokens]` |
| `[bar] widgets` | the widget list of the edge each entry names (`edge`, default top) |
| `[frame] thickness` | `thickness` of the right and bottom edges |
| `[frame] bar-width` | `thickness` of the left edge |
| `[frame] anim-scale` | `[animations] scale` |
| `[frame] workspaces` | `workspaces` on every Workspaces widget without its own; `dashboard-workspaces` for the dashboard |
| `[frame] tray-mode` | `tray-mode` on every Tray widget without its own |
| `[frame] units`, `weather-location`, `avatar` | `dashboard-units`, `dashboard-weather-location`, `dashboard-avatar` |
| `[frame] dashboard`, `launcher`, ... `= false` | the same switch in `[shell]` |
| every other `[frame]` key | the same key in `[shell]` |
