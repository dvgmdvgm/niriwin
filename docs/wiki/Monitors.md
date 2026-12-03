# Monitors

Every monitor has its own [top bar](./Top-Bar.md), its own ten [workspaces](./Workspaces.md) and its own viewport.
Two monitors never share a strip, and a window never overflows onto a neighbouring screen.

## Which monitor is active

For the mouse, the monitor under the pointer.
For the keyboard, the monitor of the window you last activated, whether by clicking, from the taskbar or with Alt+Tab.

## Keys

| Keys | Action |
|---|---|
| `Win+Shift+M` | Carry the focused column to the monitor on the right |
| `Ctrl+Win+M` | Carry the focused column to the monitor on the left |

These actions exist without a default chord; bind them in [Key Bindings](./Configuration-Key-Bindings.md):

- `focus-monitor-left`, `focus-monitor-right`, `focus-monitor N`: move the keyboard to another monitor, carrying nothing
- `move-window-to-monitor-left`, `move-window-to-monitor-right`: carry one window instead of the column

A carried column lands on whichever workspace the other monitor is showing.
Monitors are ordered by their physical position, left to right.

## Monitor identity

NiriWin recognises a monitor by its EDID: make, model and serial number, for example `SAM LC27G7xT H4ZNB02126`.
Windows renumbers its displays (`\\.\DISPLAY2`) after a display sleep, a driver reset or a re-plug; the EDID key does not change, so workspaces and rules stay with the right screen. Two identical monitors are told apart by their serial.

Every monitor's key is printed in the log when NiriWin starts (tray → Open log), on a line starting with `monitor`.
Use it wherever the config takes a monitor (`open-on-output`, `[[monitor]]`). The device name (`DISPLAY2`) is accepted too.

## Unplugging

When a monitor goes away, each of its workspaces that has windows moves to the primary monitor, into the first empty slot there, with its windows in order.
When the monitor comes back, they return to their own slots.

## Mixed DPI

Every distance in the config (gaps, margins, the focus ring, the bar) is in logical pixels and means the same physical size on every monitor, whatever its scale.

## Windows across the seam

A column that is partly scrolled past an inner monitor edge is cut at the edge of its own monitor, and what really lies beneath is shown on the neighbour, so the overhang never covers the other screen.
