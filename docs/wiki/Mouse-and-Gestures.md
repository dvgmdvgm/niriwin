# Mouse and Gestures

[![Win+wheel and dragging a window by its title bar](../media/09-mouse.gif)](../media/09-mouse.mp4)

## The mouse modifier

Mouse gestures work while you hold the **mouse modifier**, Win by default.
With it held, NiriWin takes the event and the program under the pointer never sees it; without it, the program gets everything untouched.
Change it with `[mouse] mod` in [Input](./Configuration-Input.md): `win`, `ctrl`, `alt`, `shift`, or `none` to turn the gestures off.

## Moving and resizing

| Gesture | Action |
|---|---|
| `Win` + left-drag anywhere on a window | Move the window, as if you had grabbed its title bar |
| `Win` + right-drag | Resize the column or floating window under the pointer |

Resizing with the right button:

- Horizontal movement changes the width. Press on the left half of a column to move its left edge, on the right half to move its right edge.
- Vertical movement changes the height of the window at the seam you pressed nearest, inside its column.
- Both at once work; an axis you did not move is left alone.
- No context menu opens when you let go.

Moving with the left button lets the program see one click when you press.

## The wheel

| Gesture | Action |
|---|---|
| `Win` + wheel | Workspace above / below, one per notch |
| `Win+Shift` + wheel | Carry the focused column to the workspace above / below |
| `Win` + horizontal wheel (tilt) | Focus the column to the left / right, one per notch |
| `Win` + two-finger horizontal swipe on a precision touchpad | Scroll the strip smoothly |
| `Win+Ctrl` + wheel | Zoom out into the [overview](./Overview.md), and zoom within it |

The horizontal wheel without the modifier is left to programs, so sideways scrolling in a browser or spreadsheet keeps working.
`Ctrl` + wheel without the modifier stays the program's own zoom.

In the overview the wheel works without the modifier.

How far one unit of touchpad scrolling moves the strip is `[mouse] px-per-unit`.

## Dragging a window by its title bar

Grab any window by its title bar as usual. Once it moves 16 pixels it lifts out of its column, the strip closes the gap, and a translucent thumbnail follows the pointer.
A hint shows where it will land:

- **a seam** between two columns: it becomes a new column there,
- **a bar** over the middle third of a column: it joins that column.

While you hold the window:

- **press the right button** to switch the target between the strip and the [floating layer](./Floating-Windows.md),
- **press the middle button** to pin it for the drop,
- move to the left or right edge of the screen to scroll the strip,
- move into the hot corner to carry it into the overview.

A click that never moves lifts nothing, and dragging a window's border to resize it never lifts it.

## Hot corners

Pushing the pointer into the outermost pixel of the top-left corner toggles the overview.
It fires again only after the pointer has left the corner, and stays silent while a fullscreen window is in front.
Configure corners with `hot-corners` in [Miscellaneous](./Configuration-Miscellaneous.md).

## Edge scrolling

While something is being dragged (a window, or files, text or a link), holding the pointer within 30 pixels of a screen's left or right edge scrolls the strip, faster the nearer the edge.
The view settles on a column when you drop.
Tune it with `[dnd-edge-view-scroll]` in [Miscellaneous](./Configuration-Miscellaneous.md).
