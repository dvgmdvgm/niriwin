# Floating Windows

Every monitor has a **floating layer** above its strip.
Windows there keep their own position and size and do not scroll with the strip.

[![Floating, moving, resizing and pinning a window](../media/08-floating.gif)](../media/08-floating.mp4)

## Which windows float

NiriWin floats a window on its own when:

- it is owned by another window (dialogs),
- it has no resizable frame (borderless windows, fixed-size palettes),
- it is always-on-top.

Everything else goes into a column. A window in fullscreen is not floated for lacking a frame: it is a [column](./FAQ.md#does-niriwin-support-fullscreen) the size of its monitor. A floating window that goes fullscreen enters the strip and floats again at its old rectangle when it leaves. A [window rule](./Configuration-Window-Rules.md) can say otherwise with `floating = true` or `floating = false`, and your own toggle outranks both until the window closes.

A window that fights its place on the strip (moves or resizes itself back three times in a row) is sent to the floating layer. A fullscreen window, a window that opened fullscreen (a game) and a window with a `floating = false` rule are put back into their column instead, however often they move.

## Keys

| Keys | Action |
|---|---|
| `Win+F` | Move the window between the strip and the floating layer |
| — | `switch-focus-between-floating-and-tiling`: move focus between the floating layer and the strip; no window moves (no default chord) |
| `Win+Shift+F` | Sink this monitor's floating layer below the columns, or raise it back |
| `Win+P` | Pin the window always-on-top, or unpin it; a pinned window floats |

A resizable window that is floated takes 1280×800 logical pixels; fixed-size windows keep their size. Change the size with `floating-width` and `floating-height` in [Layout](./Configuration-Layout.md).

## Sunken layer

`Win+Shift+F` sinks the floating layer under the columns, so floats stop covering your work without leaving it.
While the layer is sunken, the bar shows its layer indicator in the accent colour; click it to raise the layer again.
Pinned windows cannot be sunk. The layer is always raised when NiriWin starts.

## Sticky windows

A **sticky** float follows you: it stays on screen whichever workspace the monitor shows. Picture-in-picture video is the typical case.
A window becomes sticky through a window rule (`sticky = true`), or by being dropped with the pin aimed (see below).

The focus ring is blue around a floating window and violet around a sticky one.

## Moving windows between the strip and the layer

Drag a window by its title bar. While you hold it:

- **press the right button** to switch the target between the strip and the floating layer,
- **press the middle button** to toggle pinning for the drop.

A hint shows where the window will land: a seam between two columns (a new column), or a bar over a column (join it).
See [Mouse and Gestures](./Mouse-and-Gestures.md).
