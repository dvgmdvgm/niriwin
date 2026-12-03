# FAQ

### My keys stopped working

Most likely the window in front runs as administrator. Windows does not let a normal program hear the keyboard over an elevated one, and the same holds for the lock screen and UAC prompts.
NiriWin shows a warning glyph on every bar and explains it in the tray tooltip. It comes back as soon as a normal window is in front.
If you work with elevated programs a lot, choose **Restart with administrator rights** in the tray menu.

### A program is not being tiled

NiriWin leaves alone tool windows, windows without a caption that belong to another window, invisible and cloaked windows, child windows, the taskbar and Start, and elevated windows while it is not elevated.
**Dump refusals** in the tray menu writes a report of every window it skipped and why.
A window rule cannot force NiriWin to manage a window it refuses.

### A program floats when I want it in a column

Dialogs, windows without a resizable frame and always-on-top windows float on their own. Press `Win+F`, or add a rule with `floating = false`.
A window that keeps moving itself back after NiriWin places it is sent to the floating layer after three tries.

### A column is wider than I asked

Some programs have a minimum width: terminals that count character cells, apps with a declared minimum, players that keep an aspect ratio. The column grows to fit them.

### `Win+Left` no longer goes Back in my browser

The default bindings use Win, so programs keep their Alt chords. If a program needs a Win chord NiriWin takes, either rebind (see [Key Bindings](./Configuration-Key-Bindings.md)), or hand all keys back to that program with a rule:

```toml
[[window-rule]]
match = { exe-ends-with = "firefox.exe" }
inhibit-binds = true
```

### Pressing Win opens the Start menu after a chord

It should not: NiriWin taps an unused key (`0xE8`) between Win going down and up so Windows does not see a lone Win press. If a program of yours uses that key, pick another with `[keyboard] mask-vk`.

### Windows on other workspaces look frozen

They are. A workspace you are not looking at is parked off screen, and Windows does not repaint it. It updates the moment you go there.

### Chrome or Electron windows flash black when they scroll in

Chromium-based programs stop painting while parked and take 30 to 80 ms (Steam about 200 ms) to paint again. NiriWin covers the movement with a picture of the window, but the first frames can be black.

### Can NiriWin use Windows virtual desktops?

No. NiriWin works on the virtual desktop it started on and sleeps on all the others: it moves nothing there and its bar is not shown. Use them as a place where NiriWin is simply absent. Use NiriWin's own [workspaces](./Workspaces.md) instead.

### Does NiriWin support fullscreen?

Yes. A fullscreen window is a column of the strip the size of its monitor, so the strip still scrolls from it to its neighbours and back. A program that goes fullscreen itself (F11, a player's button, a borderless game) becomes such a column, and returns to the width it had when it leaves fullscreen. `fullscreen-window` (`Ctrl+Win+F` by default) does the same for any window, and a second press restores it. A window you floated by hand, or one a `floating = true` rule keeps floating, stays floating. If a program fights its place three times in a row it floats, as anywhere else; a fullscreen program that merely snaps back over its monitor is sent back instead.

[![A fullscreen column](../media/10-fullscreen.gif)](../media/10-fullscreen.mp4)

### I edited `niriwin.toml` and nothing changed

The file is read once, at startup. Exit NiriWin and start it again, or make the change in the [settings window](./Settings-Window.md), which applies it live.

### Something in my config is ignored

Open the log (tray → Open log). Every key NiriWin did not understand is named there with `config: ignored …`.

### Something went wrong and windows are off screen

Press `Ctrl+Alt+Shift+Esc`. NiriWin exits, and its watchdog brings every window back on screen. See [Recovery and the Data Folder](./Recovery-and-Data.md).

### How is this different from niri?

niri is a Wayland compositor: it draws every window itself. NiriWin runs on top of Windows' own window manager and moves real windows, so:

- hidden windows are parked off screen rather than not drawn, and freeze on their last frame;
- programs can refuse a size or a position;
- there are ten fixed workspaces per monitor rather than a dynamic list;
- a dragged window's thumbnail is shrunk, where niri only dims it.

Action and config names follow niri wherever there is an equivalent.
