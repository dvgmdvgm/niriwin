# KeyTips and the Chord Sheet

## KeyTips

KeyTips let you click any button, field or link of the program in front without the mouse.

1. Press `Win+H`.
2. A short letter label appears on every control of the window in front that you could click: enabled, keyboard-focusable and fully on screen. Its open menus and drop-downs get labels too.
3. Type a label. NiriWin clicks the centre of that control and puts the pointer back where it was.

| Key | Action |
|---|---|
| Letters | Narrow down; the labels that no longer match dim |
| `Shift` + letters | Right-click instead |
| `Backspace` | Take back a letter |
| `Esc` | Leave KeyTip mode |

Any other key, a mouse click, or another window coming to the front ends KeyTip mode.
If the window has no controls NiriWin can find within half a second, you see **No controls**.

All labels in one window have the same length, assigned in reading order.
The letters come from `[keyboard] keytip-alphabet` (most comfortable first); see [Input](./Configuration-Input.md).

KeyTips use UI Automation, so they work as well as a program describes its controls to screen readers.
They do not work on the taskbar and desktop, on NiriWin's own windows, or on elevated windows while NiriWin is not elevated.

[![KeyTips on Calculator](../media/11-keytips.gif)](../media/11-keytips.mp4)

## The chord sheet

Hold a modifier, or a set of them, for 400 ms without pressing a key, and a sheet lists every binding that starts with exactly that set: hold Win to see the `Win+…` chords, Win+Shift to see the `Win+Shift+…` ones.
The sheet reads your live bindings, so it changes when you rebind.

Pressing any key hides it until you let go of all the modifiers.
Letting go of Win or Alt after the sheet has appeared does not open the Start menu or a menu bar.

The sheet stays quiet in the overview, in KeyTip mode, over a window whose rule sets `inhibit-binds`, and over NiriWin's own windows.
Turn it off with `[keyboard] chord-sheet = false`.

[![The chord sheet while Win is held](../media/12-chord-sheet.gif)](../media/12-chord-sheet.mp4)
