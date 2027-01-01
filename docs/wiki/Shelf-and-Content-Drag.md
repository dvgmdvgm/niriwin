# Shelf and Content Drag

A **content drag** is a program's own drag and drop: files out of Explorer, text out of an editor, a link out of a browser.
NiriWin cannot see the start of such a drag, and it cannot shrink other programs' windows, so it does not guess. It helps once the dragged item enters the [top bar](./Top-Bar.md), which is NiriWin's own window and knows for certain that something is being dragged over it.

From the bar you can:

- carry the item into the [overview](./Overview.md) and drop it on a window there,
- set it aside on the shelf,
- scroll the strip by holding the pointer at a screen edge.

Holding a dragged item over a window on the strip for 750 ms brings that window to the front, so you can drop into it.
`Esc` cancels the drag in the source program.

[![Dragging text onto the bar and out of the shelf](../media/13-shelf.gif)](../media/13-shelf.mp4)

## The shelf

The shelf is a place to put things down and pick them up later. It is **off by default**: switch it on with

```toml
[content-drag]
shelf = true
```

or on the **Content drag** tab of the [settings window](./Settings-Window.md).

With the shelf on, the bar shows a **Shelf** button (on the right by default; `[shelf] button` moves it).

- Drop a dragged file, text or link on the Shelf button to set it aside.
- Click the button, or hold a dragged item over it, to open the shelf panel.

The panel opens below the bar and never takes the keyboard focus from your work.
Cards are grouped into Text, Code, Links, Files, Media and Colors.

- Drag a card into any window to drop it there. Copying leaves the card on the shelf; moving files takes it off.
- The `+` on a card inserts it: NiriWin puts it on the clipboard and presses Ctrl+V in the window you were working in.
- Tick cards, or draw a rectangle around them, to select several; the bottom bar offers Clear, Invert and Insert.

Link previews never touch the network.
The shelf lives in memory only and is empty after NiriWin restarts.

## Clipboard history

With `[shelf] clipboard-history = true` the panel gets a **Clipboard** tab listing what you copied while NiriWin runs, newest first.
It keeps the last 25 entries (`clipboard-size`, 10 to 100). Entries a program marks as private, such as passwords from a password manager, are skipped.
Text is kept in memory only. Copied pictures are saved as PNG files in `data\clipboard\` and deleted when NiriWin starts or exits.

While the launcher Rustauncher runs with its own clipboard history on, the tab shows that history instead, its pinned entries first. Removing a card removes the entry in the launcher too. When the launcher closes, what was shown stays and NiriWin goes on collecting by itself.

## Settings

See `[content-drag]`, `[shelf]` and `[dnd-edge-*]` in [Miscellaneous](./Configuration-Miscellaneous.md).
`toggle-shelf-panel` (`Win+V`) opens the panel from the keyboard.
