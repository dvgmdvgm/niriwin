# Configuration: Miscellaneous

```toml
hot-corners = ["top-left"]
hot-corner-effects = ["ripple"]

[[monitor]]
key = "SAM LC27G7xT H4ZNB02126"
hot-corners = "off"

[content-drag]
shelf = false
keyboard = true
guess = false
hold-ms = 400

[shelf]
button = "right"
open-on-hold = true
clipboard-history = false
clipboard-size = 25

[dnd-edge-view-scroll]
trigger-width = 30
delay-ms = 100
max-speed = 1500

[dnd-edge-workspace-switch]
trigger-height = 50
delay-ms = 100
max-speed = 1500
```

The values above are the defaults, except the `[[monitor]]` entry, which is an example.

## `hot-corners`

A top-level key, written above the first `[section]`. The screen corners that toggle the [overview](./Overview.md) when the pointer reaches them: a list of `"top-left"`, `"top-right"`, `"bottom-left"`, `"bottom-right"`, or `"off"`.

## `hot-corner-effects`

A top-level key. What a hot corner shows when it fires, any number at once: a list of `"ripple"` (glowing rings spread out of the corner), `"glow"` (a soft bloom swells in the corner), `"sweep"` (light runs along both screen edges), `"arc"` (a quarter ring fills at the corner and flashes), `"sparks"` (a fan of sparks), `"wash"` (an accent tint spreads over the screen), or `"off"`. In the accent colour; nothing plays while animations are off.

## `[[monitor]]`

Per-monitor settings. `key` is the monitor's EDID key (see [Monitors](./Monitors.md#monitor-identity)).

| Key | Description |
|---|---|
| `key` | Required |
| `hot-corners` | Overrides the top-level `hot-corners` on this monitor |

## `[content-drag]`

How NiriWin helps when you drag files, text or links between programs. See [Shelf and Content Drag](./Shelf-and-Content-Drag.md).

| Key | Default | Description |
|---|---|---|
| `shelf` | `false` | Turn on the shelf and its button on the bar |
| `keyboard` | `true` | Keep the strip's key bindings working while you drag |
| `guess` | `false` | Treat any mouse button held and moved 8 pixels as a drag, so edge scrolling works before the item reaches the bar. May misfire while you select text or draw. |
| `hold-ms` | `400` | How long a dragged item must be held over a target before it acts, 150 to 2000 |

## `[shelf]`

| Key | Default | Description |
|---|---|---|
| `button` | `"right"` | Where the Shelf button sits on the bar: `"workspaces"`, `"centre"` or `"right"` (lower case) |
| `open-on-hold` | `true` | Holding a dragged item over the Shelf button opens the panel |
| `clipboard-history` | `false` | Keep a history of what you copy on the panel's Clipboard tab |
| `clipboard-size` | `25` | How many clipboard entries to keep, 10 to 100 |

## `[dnd-edge-view-scroll]`, `[dnd-edge-workspace-switch]`

Edge scrolling while something is being dragged, with niri's names and defaults. File only; not in the settings window.

| Key | Description |
|---|---|
| `trigger-width` / `trigger-height` | The width of the band along the left and right edges, or the height of the band along the top and bottom, in pixels |
| `delay-ms` | How long the pointer must stay in the band before scrolling starts |
| `max-speed` | The speed at the very edge, in pixels per second |
