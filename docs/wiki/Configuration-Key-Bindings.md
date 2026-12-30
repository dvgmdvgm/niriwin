# Configuration: Key Bindings

Bindings live in the `[bindings]` section, one line per action:

```toml
[bindings]
focus-column-left = "Win+Left"
toggle-full-width = "Win+Shift+Return"
workspace-down = "none"
"focus-workspace 3" = "Win+3"
```

- The name on the left is an action; the chord on the right replaces **all** of its default chords. An action has one chord.
- Actions you do not mention keep their defaults.
- `"none"` or `""` removes the chord and gives it back to Windows.
- Actions that take a number carry it in the key, in quotes, counted from 1: `"focus-workspace 3"`.
- If two actions get the same chord, the later line wins.
- An unknown action or a chord NiriWin cannot read is named in the log and skipped.

## Chord syntax

Modifiers and one key, joined by `+`, in any order and case:

- Modifiers: `Win` (or `Super`, `Meta`), `Ctrl` (or `Control`), `Alt`, `Shift`. Left and right keys count as the same.
- Keys: `A`–`Z`, `0`–`9`, `F1`–`F24`, `Left`, `Right`, `Up`, `Down`, `Home`, `End`, `PageUp` (`PgUp`), `PageDown` (`PgDn`), `Insert` (`Ins`), `Delete` (`Del`), `Backspace`, `Tab`, `Space`, `Enter` (`Return`), `Esc` (`Escape`), `Comma`, `Period` (`Dot`), `Slash`, `Backslash`, `Semicolon`, `Quote` (`Apostrophe`), `Grave` (`Backtick`, `Tilde`), `Minus` (`Dash`), `Equals` (`Equal`), `LBracket`, `RBracket`.
- Any other key by its virtual-key code: `"Ctrl+Win+0xBA"`.

There are no modifier groups: `Win+Left` and `Win+Shift+Left` are two unrelated chords. Holding an extra modifier makes a different chord, which goes to the program.

## Keys you cannot take

- `Win+L` and `Ctrl+Alt+Del` never reach any program.
- The [masking key](./Configuration-Input.md#mask-vk).
- `Ctrl+Alt+Shift+Esc` is the emergency exit, held by the watchdog.

The defaults take Win chords that Windows uses too: Snap on `Win+arrows`, `Win+A`, `Win+V`, `Win+H`, `Win+D`, `Win+X` and `Win+digits` do NiriWin's job while it runs. `Alt+Tab`, `Alt+F4`, `Win+Esc`, `Ctrl+Esc` and `Ctrl+Shift+Esc` are left to Windows.

No binding works while an elevated window is in front, unless NiriWin is elevated too.
A [window rule](./Configuration-Window-Rules.md) with `inhibit-binds = true` hands every chord to that program while it is in front.

## Using Alt instead of Win

The defaults use Win, like niri uses Super. To keep Windows' own Win shortcuts, move the actions you use to Alt; for example:

```toml
[bindings]
focus-column-left = "Alt+Left"
focus-column-right = "Alt+Right"
move-column-left = "Alt+Shift+Left"
move-column-right = "Alt+Shift+Right"
workspace-up = "Alt+Up"
workspace-down = "Alt+Down"
toggle-overview = "Alt+A"
"focus-workspace 1" = "Alt+1"
"move-column-to-workspace 1" = "Alt+Shift+1"
"move-window-to-workspace 1" = "Ctrl+Alt+1"
# … and so on for every action you use
```

The price of Alt: programs lose those Alt chords, such as Back and Forward on `Alt+Left` / `Alt+Right` in browsers.

## Actions

**Win** moves focus, **Win+Shift** carries the column, **Ctrl+Win** carries one window.
`—` means no default chord.

### Columns on the strip

| Action | Default | Description |
|---|---|---|
| `focus-column-left` | `Win+Left` | Focus the column to the left |
| `focus-column-right` | `Win+Right` | Focus the column to the right |
| `focus-column-first` | `Win+Home` | Focus the first column |
| `focus-column-last` | `Win+End` | Focus the last column |
| `focus-column N` | — | Focus the Nth column |
| `move-column-left` | `Win+Shift+Left` | Move the column left |
| `move-column-right` | `Win+Shift+Right` | Move the column right |
| `move-column-to-first` | `Win+Shift+Home` | Move the column to the start |
| `move-column-to-last` | `Win+Shift+End` | Move the column to the end |
| `center-column` | `Win+C` | Scroll so the column is centred |

### Windows in a column

| Action | Default | Description |
|---|---|---|
| `focus-window-up` | `Win+PageUp` | Focus the window above |
| `focus-window-down` | `Win+PageDown` | Focus the window below |
| `move-window-up` | `Ctrl+Win+PageUp` | Move the window up in its column |
| `move-window-down` | `Ctrl+Win+PageDown` | Move the window down in its column |
| `consume-or-expel-window-left` | `Win+Comma` | As in niri: send your window into the column on the left (it keeps the focus and, in a tabbed column, becomes the visible tab); in a column with others, push it out into a new column on the left |
| `consume-or-expel-window-right` | `Win+Period` | The same to the right |
| `consume-window-from-left` | — | Pull the focused window of the left column into this one; the focus stays on your window |
| `consume-window-from-right` | — | Pull the focused window of the right column into this one; the focus stays on your window |
| `expel-window-to-left` | `Win+Shift+Comma` | Push the window out into a new column on the left |
| `expel-window-to-right` | `Win+Shift+Period` | Push the window out into a new column on the right |
| `toggle-tabbed-mode` | `Win+W` | Show the column as [tabs](./Tabs.md), or back |

### Width

| Action | Default | Description |
|---|---|---|
| `width-wider` | `Win+T` | Next wider width preset (1/3 → 1/2 → 2/3 → full, then around) |
| `width-narrower` | `Win+Shift+T` | Next narrower preset |
| `reset-column-width` | `Win+Shift+R` | Back to the width new columns get |
| `toggle-full-width` | — | Full width, or back to the previous width |
| `expand-column-to-available-width` | — | Grow the column into the space the viewport is not using |

There are no height actions; change heights with `Win` + right-drag.
The presets are set with `width-cycle` in [Layout](./Configuration-Layout.md).

### Workspaces

| Action | Default | Description |
|---|---|---|
| `workspace-up` | `Win+Up` | Workspace above |
| `workspace-down` | `Win+Down` | Workspace below |
| `focus-workspace N` | `Win+1` … `Win+0` | Workspace N (`0` is 10) |
| `focus-workspace-previous` | — | The workspace this monitor showed before |
| `move-column-to-workspace-up` | `Win+Shift+Up` | Carry the column up |
| `move-column-to-workspace-down` | `Win+Shift+Down` | Carry the column down |
| `move-column-to-workspace N` | `Win+Shift+1` … `0` | Carry the column to workspace N |
| `move-window-to-workspace-up` | `Win+Shift+PageUp` | Carry the window up |
| `move-window-to-workspace-down` | `Win+Shift+PageDown` | Carry the window down |
| `move-window-to-workspace N` | `Ctrl+Win+1` … `0` | Carry the window to workspace N |

### Monitors

| Action | Default | Description |
|---|---|---|
| `focus-monitor-left` | — | Move the keyboard to the monitor on the left |
| `focus-monitor-right` | — | Move the keyboard to the monitor on the right |
| `focus-monitor N` | — | The Nth monitor, counted left to right |
| `move-column-to-monitor-left` | `Ctrl+Win+M` | Carry the column to the monitor on the left |
| `move-column-to-monitor-right` | `Win+Shift+M` | Carry the column to the monitor on the right |
| `move-window-to-monitor-left` | — | Carry the window to the monitor on the left |
| `move-window-to-monitor-right` | — | Carry the window to the monitor on the right |

### Floating

| Action | Default | Description |
|---|---|---|
| `toggle-window-floating` | `Win+F` | Float or tile the window |
| `toggle-floating-layer` | `Win+Shift+F` | Sink or raise this monitor's floating layer |
| `fullscreen-window` | `Ctrl+Win+F` | Cover the monitor with this window's column, or restore it |
| `toggle-window-pinned` | `Win+P` | Pin the window always-on-top, or unpin |
| `switch-focus-between-floating-and-tiling` | — | Move focus between the floating layer and the strip |

### Overview

| Action | Default | Description |
|---|---|---|
| `toggle-overview` | `Win+A` | Open or close the [overview](./Overview.md) |
| `overview-zoom-in` | — | Zoom in one step (in the overview, also bare `=`) |
| `overview-zoom-out` | — | Zoom out one step, opening the overview from the strip (in the overview, also bare `-`) |

### Other

| Action | Default | Description |
|---|---|---|
| `close-window` | `Win+Shift+Q` | Ask the window in front to close |
| `minimize-window` | `Win+M` | Ask the window in front to minimise |
| `keytip-click` | `Win+H` | Start [KeyTips](./KeyTips-and-Chord-Sheet.md) on the window in front |
| `toggle-shelf-panel` | `Win+V` | Open or close the [shelf](./Shelf-and-Content-Drag.md) |
| `exit` | `Win+Shift+E` | Quit NiriWin |

### System

Ten more actions, none with a default chord. Each but `next-skin` shows the on-screen display (a slider for volume and brightness, an on / off glyph for mute and night light, the track title for media). They can be bound to a chord here, and to a widget or an edge zone in the [Shell](./Configuration-Shell.md#zone-bindings).

| Action | Description |
|---|---|
| `volume-up`, `volume-down` | Change the volume by the shell's `step` (10 %) |
| `toggle-mute` | Mute or unmute |
| `brightness-up`, `brightness-down` | Change the brightness by `step` |
| `toggle-night-light` | Switch Windows' own night light (Settings shows the same state) |
| `media-play-pause`, `media-next`, `media-previous` | Drive the session the Media widget shows |
| `next-skin` | The shell's next [skin](./Configuration-Shell.md#skins), round to the first |

`close-window` and `minimize-window` act on whatever window Windows has in front, managed or not; the program may decline.

## Retired names

`consume-window` and `expel-window` were replaced by the left and right versions above. Using them logs a *retired* line and does nothing.
