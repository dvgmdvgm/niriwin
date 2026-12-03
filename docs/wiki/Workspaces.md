# Workspaces

Every monitor has **ten workspaces**, stacked vertically, numbered 1 to 10.
All ten are always there, empty or not; NiriWin does not create or destroy workspaces as you use them.
Each workspace has its own strip of columns.

This is the one place NiriWin departs from niri's model on purpose: niri keeps a dynamic list with one empty workspace at the bottom; NiriWin keeps ten fixed slots so that `Win+1` … `Win+0` always mean the same place.

[![Switching workspaces and carrying a column](../media/06-workspaces.gif)](../media/06-workspaces.mp4)

## Switching

| Keys | Action |
|---|---|
| `Win+Up` / `Win+Down` | Workspace above / below |
| `Win+1` … `Win+0` | Workspace 1 … 10 |
| `Win+Shift+Up` / `Win+Shift+Down` | Carry the focused column to the workspace above / below |
| `Win+Shift+1` … `Win+Shift+0` | Carry the focused column to workspace N |
| `Win+Shift+PageUp` / `Win+Shift+PageDown` | Carry only the focused window up / down |
| `Ctrl+Win+1` … `Ctrl+Win+0` | Carry only the focused window to workspace N |
| `Win` + wheel | Workspace above / below, one per notch |
| `Win+Shift` + wheel | Carry the focused column up / down |

`focus-workspace-previous` (back to the workspace you looked at before) exists but has no default chord; bind it in [Key Bindings](./Configuration-Key-Bindings.md).

Workspace numbers are per monitor: `Win+3` goes to workspace 3 of the monitor you are working on.

You can also click a workspace pill on the [top bar](./Top-Bar.md), or pick one in the [overview](./Overview.md).

## What happens to the workspace you leave

Windows has no way to hide a window cheaply, so the windows of the workspace you leave are parked off screen, all at once.
They stay real windows, in the taskbar and Alt+Tab, but they stop repainting until you come back: a parked window shows its last frame, and hardware-accelerated video may come back black for a moment.

Selecting a parked window from the taskbar or Alt+Tab brings you to its workspace.

## Empty workspaces

When you close the last window of a workspace, you stay on that empty workspace, as in niri.
Set `stay-on-empty-workspace = false` in [Layout](./Configuration-Layout.md) to follow Windows to whatever window it activates next instead.

## Names

A workspace can carry a name, declared in the config:

```toml
[[workspace]]
name = "web"
slot = 2
```

The bar then shows the pill as `2 · web`, and a [window rule](./Configuration-Window-Rules.md) can send programs there with `open-on-workspace = "web"`.
A name labels one of the ten slots; it does not create a workspace.
See [Named Workspaces and Columns](./Configuration-Named-Workspaces.md).
