# Overview

The overview shows every workspace of every monitor at once, as miniatures on a zoomable canvas.
Use it to find a window, or to rearrange windows and columns across workspaces and monitors by dragging.

[![The overview](../media/07-overview.gif)](../media/07-overview.mp4)

## Opening

- `Win+A` toggles the overview on every monitor at once.
- Push the pointer into the top-left corner of a screen (the very last pixel). This hot corner is silent while a fullscreen window is in front. Choose other corners, or none, with `hot-corners` in [Miscellaneous](./Configuration-Miscellaneous.md).
- `Win+Ctrl` + wheel zooms out of the strip into the overview.

It opens at 50 % zoom; change that with `overview-zoom` in [Layout](./Configuration-Layout.md).

The workspace each monitor is showing is live; the others show their last frame.
While the overview is open no real window moves: your edits are applied in one go when it closes.

It is drawn in the look of the [skin](./Configuration-Shell.md#skins) that is on.

## Keyboard

| Keys | Action |
|---|---|
| Arrow keys | Walk the frame: left/right along the strip, up/down between workspaces, across monitor edges |
| `Enter` | Leave the overview at the framed item |
| `Esc` | Leave the overview |
| `=` or `+` / `-` | Zoom in / out |

All your ordinary bindings work in the overview too.
Typing anything else is swallowed, so keys never reach a hidden window.

## Mouse

- Click a miniature to land there.
- Drag a window by its tile, or a column by its plate, to another place, workspace or monitor.
- The wheel scrolls without a modifier: vertically between workspace rows, horizontally along the strip.
- `Ctrl` + wheel, or a pinch on a touchpad, zooms. The zoom bar on the right edge zooms with the plain wheel.
- Zooming in far enough lands you back on the strip.

## niri compatibility switches

Three behaviours can follow niri exactly, set in [Layout](./Configuration-Layout.md):

| Key | Default | niri value |
|---|---|---|
| `overview-left-drag` | `ours`: left-drag on the background pans along one axis | `niri`: no panning; a click closes the overview on that workspace |
| `overview-shift-wheel` | `focus`: Shift+wheel focuses the neighbouring column | `carry`: Shift+wheel carries the column to another workspace |
| `overview-load-hold` | `ring`: holding a dragged item over a target shows a ring and three blinks | `niri`: lands after a plain 750 ms with no indicator |

The [top bar](./Top-Bar.md) stays visible and clickable in the overview.
