# Configuration: Window Rules

Window rules adjust how NiriWin treats particular programs.

```toml
[[window-rule]]
name = "Browser"
match = { exe-ends-with = "firefox.exe", title-not-contains = "Private Browsing" }
open-on-workspace = "web"
default-width = "1/2"

[[window-rule]]
name = "Picture in picture"
match = { title-equals = "Picture-in-Picture" }
floating = true
sticky = true
floating-size = "480x270"
floating-position = "24,24"
relative-to = "bottom-right"

[[window-rule]]
name = "Games"
match = { exe-contains = "\\steamapps\\" }
inhibit-binds = true
hold-focus = true
```

The easiest way to write a rule is the **Rules** tab of the [settings window](./Settings-Window.md): **Pick Window** shows a window's program, class and title and creates a rule for it. Rules saved there go to `data\rules.toml`. When that file exists, `[[window-rule]]` entries in `niriwin.toml` are ignored; see [Introduction](./Configuration-Introduction.md#other-files).

## Matching

`match` lists the conditions; a window must meet all of them. To match one thing **or** another, write two rules.
A rule without `match` applies to every window.

A condition is `<field>-<operator> = "text"`:

| Field | What it reads |
|---|---|
| `class` | The window class |
| `exe` | The full path of the program's executable |
| `title` | The window title |

| Operator | Meaning |
|---|---|
| `equals` | The whole value |
| `contains` | Anywhere in the value |
| `starts-with` | At the start |
| `ends-with` | At the end |

Insert `not-` to negate: `exe-not-ends-with`. All comparisons ignore case.
A field NiriWin cannot read matches nothing, negated or not.

There are no regular expressions. A condition NiriWin does not know drops the whole rule, so a typo never makes a rule catch more than you meant; the log names it.

`name` is a label for the settings window, which groups rules that share one. It does not affect matching.

## Properties

Rules apply in file order. When several rules match, switches set to `true` by any of them apply, and for every other property the first rule that sets it wins.

### Live properties

These are checked again whenever anything about the window changes. They **cannot be used in a rule that matches on `title`**: such a rule keeps its other properties, and the log names the ones skipped.

| Property | Description |
|---|---|
| `exclude = true` | Never manage this window |
| `floating = true` / `false` | Put it in the floating layer, or in a column. Your own `Win+F` still overrides it. |
| `sticky = true` | Float and follow whichever workspace the monitor shows |
| `inhibit-binds = true` | While this window is in front, every chord goes to it, not to NiriWin. Works for windows NiriWin does not manage too. |
| `hold-focus = true` | Only you can take the foreground away from this window: a click, Alt+Tab, Win or a NiriWin chord. Other programs popping up cannot. |
| `active-opacity = 90` / `inactive-opacity = 70` | How opaque the window is while focused / unfocused, 20 to 100 percent, over `[window]`'s values. These two may be used in a rule that matches on `title`, and follow the title as it changes. |
| `open-fullscreen = true` | Let the window cover its monitor. Without it a window that opens fullscreen (a game, a player) is tiled as an ordinary column; Ctrl+Win+F still toggles fullscreen by hand. |

`floating = false` cannot make NiriWin manage a window it refuses (see [FAQ](./FAQ.md#a-program-is-not-being-tiled)).

### Opening properties

These place the window when it appears, and are applied again only while the window still has the value NiriWin gave it. They may match on `title`.

| Property | Description |
|---|---|
| `open-on-workspace = "web"` | Open on a [named workspace](./Configuration-Named-Workspaces.md). Takes priority over the two below. |
| `open-on-output = "DISPLAY2"` | Open on this monitor's current workspace. EDID key or device name. |
| `open-on-workspace-slot = 3` | Open on slot 1–10 of `open-on-output`'s monitor, or of the primary |
| `default-width = "1/2"` | Width of the window's column, as in [Layout](./Configuration-Layout.md#default-width) |
| `open-in-column = "terminals"` | Open in a [named column](./Configuration-Named-Workspaces.md#named-columns) |
| `floating-size = "1200x800"` | Size when floating, in logical pixels |
| `floating-position = "24,24"` | Position when floating, in logical pixels from `relative-to` |
| `relative-to = "top-left"` | The corner or side `floating-position` counts from: `top-left` (default), `top-right`, `bottom-left`, `bottom-right`, `top`, `bottom`, `left`, `right`. A side centres the window along it. |

A name that is not declared is reported in the log, and the window opens as usual.

### Other

| Property | Description |
|---|---|
| `corners = "square"` | Corner shape for this window: `round`, `small`, `square` |

## Examples

Keep a game from being arranged and from losing the keyboard:

```toml
[[window-rule]]
match = { exe-ends-with = "game.exe" }
exclude = true
inhibit-binds = true
hold-focus = true
```

Open chat on the second monitor:

```toml
[[window-rule]]
match = { exe-ends-with = "Telegram.exe" }
open-on-output = "DISPLAY2"
default-width = "1/3"
```

Send one program's Settings window to its own workspace:

```toml
[[window-rule]]
match = { exe-ends-with = "obs64.exe", title-starts-with = "Settings" }
open-on-workspace = "stream"
```

(A title rule cannot use `floating`; to float such a window, press `Win+F` once.)
