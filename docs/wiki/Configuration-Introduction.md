# Configuration: Introduction

NiriWin is configured in `data\niriwin.toml`, in the `data\` folder beside `niriwin.exe`.
The file is [TOML](https://toml.io). It is optional: with no file, every setting has its default, and NiriWin never creates one on its own.

You rarely need to write it by hand. The [settings window](./Settings-Window.md) edits the same file and keeps your comments, key order and spacing.

## When it is read

**At startup, and again live whenever the file changes on disk** (checked about once a second;
the actions panel's **Reload config** forces it). A hand edit therefore applies without a restart.
A file that is not valid TOML is not reloaded: NiriWin keeps the last config that worked and says why.
`rules.toml` is re-read together with it; `open-on-output` is honoured only at startup.
Changes made in the settings window apply immediately and are written on **Apply** or **Save & Close**;
NiriWin's own write is not mistaken for a hand edit.

## Mistakes are skipped, not fatal

A key NiriWin does not know, a value of the wrong type, or a number out of range is named in the log and skipped; the rest of the file still applies and that setting keeps its default. Numbers out of range are not clamped.
A file that is not valid TOML at all is ignored as a whole, and NiriWin will not write to it until you fix it.

The first problem in a session raises a tray notification; click it to open the log. Look for lines like:

```
config: ignored layout.gap
config: retired bindings.consume-window; write bindings.consume-window-from-right instead
rule: dropped whole; its match names window-rule.match.class-regex, which this version does not know
```

Keys are never renamed or given a new meaning, so an old file keeps working. A key that was withdrawn is reported as *retired* with its replacement.

## Sections

| Section | Page |
|---|---|
| `[keyboard]`, `[mouse]`, `[experimental]` | [Input](./Configuration-Input.md) |
| `[bindings]` | [Key Bindings](./Configuration-Key-Bindings.md) |
| `[window]`, `[layout]` | [Layout](./Configuration-Layout.md) |
| `[appearance]` | [Appearance](./Configuration-Appearance.md) |
| `[shell]` (and the old `[bar]`, `[frame]`) | [Shell](./Configuration-Shell.md) |
| `[[workspace]]`, `[[column]]` | [Named Workspaces and Columns](./Configuration-Named-Workspaces.md) |
| `[[window-rule]]` | [Window Rules](./Configuration-Window-Rules.md) |
| `[animations]` | [Animations](./Configuration-Animations.md) |
| `hot-corners`, `hot-corner-effects`, `[[monitor]]`, `[content-drag]`, `[shelf]`, `[dnd-edge-view-scroll]`, `[dnd-edge-workspace-switch]` | [Miscellaneous](./Configuration-Miscellaneous.md) |

A table can be written either way TOML allows: `[mouse]` with keys below it, or `mouse = { mod = "alt" }`.

## Conventions

- Distances are whole **logical pixels**: they scale with each monitor's DPI, so they mean the same size everywhere.
- Words such as `"always"` or `"round"` are case-insensitive.
- Colours are `"#RRGGBB"`.
- Monitors are named by their EDID key or device name; see [Monitors](./Monitors.md).

## A small example

```toml
[bindings]
focus-column-left = "Win+Left"
focus-column-right = "Win+Right"

[window]
default-width = "1/2"

[layout]
gap = 12
center-focused-column = "on-overflow"

[[workspace]]
name = "web"
slot = 2

[[window-rule]]
match = { exe-ends-with = "firefox.exe" }
open-on-workspace = "web"
```

## Other files

Window rules saved from the settings window go to `data\rules.toml`, in the same `[[window-rule]]` syntax.
**When `rules.toml` exists and is valid, the `[[window-rule]]` entries in `niriwin.toml` are ignored.** Keep your rules in one place.
Problems inside `rules.toml` are not reported in the log; if a rule there seems not to work, check it in the settings window.
