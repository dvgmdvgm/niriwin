# Tabs

A column can be shown **tabbed**: one of its windows fills the column, and the others wait behind it as tabs.

Press `Win+W` to toggle the focused column between normal and tabbed.
The display mode changes only when you ask; NiriWin never switches it on its own.

[![A tabbed column](../media/05-tabs.gif)](../media/05-tabs.mp4)

## The tab strip

Above every tabbed column NiriWin draws a tab strip with one tab per window.

- Click a tab to switch to that window.
- `Win+PageUp` / `Win+PageDown` switch tabs, the same keys that move focus inside a normal column.
- Press on the strip and drag to carry the whole column: to another place on the strip, another workspace or another monitor. The tab strip is the column's handle for the mouse.

Every tabbed column shows its strip, focused or not; a tabbed column of one window has none. Each strip moves with its own column while the strip scrolls.
It lies with its column: a floating window, a menu or a panel of the shell that covers the column covers the strip too.
Its height is `tab-strip` in [Appearance](./Configuration-Appearance.md) (24 logical pixels by default); `0` turns it off.

The hidden tabs are parked windows, like columns outside the viewport: still in the taskbar and Alt+Tab, frozen on their last frame.

## Building a tabbed column

Pull windows into a column with `Win+Comma` (from the left neighbour) and `Win+Period` (from the right), then press `Win+W`.
Push a window back out into its own column with `Win+Shift+Comma` / `Win+Shift+Period`.

You can also drag a window by its title bar onto the middle of a column to join it.

## Tabbing programs together automatically

Declare a named column and send programs into it with a rule:

```toml
[[column]]
name = "terminals"
display = "tabbed"

[[window-rule]]
match = { exe-ends-with = "WindowsTerminal.exe" }
open-in-column = "terminals"
```

See [Named Workspaces and Columns](./Configuration-Named-Workspaces.md).
