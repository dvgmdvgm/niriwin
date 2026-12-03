# Configuration: Named Workspaces and Columns

## Named workspaces

Every monitor has ten [workspaces](./Workspaces.md) whether you name them or not. A name labels one of them, so that the bar shows it and window rules can aim at it.

```toml
[[workspace]]
name = "web"
slot = 2

[[workspace]]
name = "chat"
open-on-output = "DELL U2720Q 8XYZ123"

[[workspace]]
name = "music"
```

| Key | Description |
|---|---|
| `name` | Required. What rules use in `open-on-workspace`. |
| `slot` | Which of the ten slots, 1 to 10. Without it, the first slot of that monitor nobody named, in file order. |
| `open-on-output` | Which monitor, by its EDID key or device name (`"DISPLAY2"`). Without it, the primary monitor. |

Names with a `slot` are placed first, then the others take the free slots. If two names ask for the same slot, the first one gets it and the log names the second.

A monitor that is not connected sends its named workspaces to the primary monitor; the log says so.
Find your monitors' EDID keys in the log; see [Monitors](./Monitors.md#monitor-identity).

The bar shows a named workspace as `2 · web`. Unnamed workspaces are known by their number.

More than ten names for one monitor are allowed, but the eleventh and later can only be reached by `workspace-down` or a rule.

Names are honoured at startup, and again when you change them in the settings window. Renaming moves labels, never windows.

## Named columns

A named column lets window rules gather programs into one column, often as tabs.

```toml
[[column]]
name = "terminals"
display = "tabbed"

[[window-rule]]
match = { exe-ends-with = "WindowsTerminal.exe" }
open-in-column = "terminals"

[[window-rule]]
match = { exe-ends-with = "pwsh.exe" }
open-in-column = "terminals"
```

| Key | Description |
|---|---|
| `name` | Required. What rules use in `open-in-column`. |
| `display` | `"normal"` (default) or `"tabbed"`. Applied when the column is born; you can toggle it afterwards. |

Declaring a column creates nothing. The column appears when the first matching window opens and disappears when its last window closes. Each workspace has at most one column of a given name.
The width comes from the `default-width` of the rule whose window created the column.
