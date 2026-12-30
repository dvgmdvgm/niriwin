# Getting Started

## Requirements

- Windows 11. Windows 10 version 2004 or later has code paths but is untested.
- A GPU with hardware Direct3D 11. There is no software fallback: without it NiriWin shows a message box, writes `data\gpu-failure.txt` and exits.
- The Segoe Fluent Icons font (Windows 11) or Segoe MDL2 Assets (Windows 10).

Administrator rights are not needed and not asked for.

## Installing

Download the zip from the [latest release](https://github.com/dvgmdvgm/niriwin/releases/latest), unzip it anywhere and run `niriwin.exe`. There is no installer.
The exe is not code-signed yet, so SmartScreen may warn you once: More info, then Run anyway.

## Building

To build it yourself, use a Rust toolchain and the MSVC linker, **from PowerShell or cmd**: in Git Bash the GNU `link` shadows MSVC's `link.exe`.

```powershell
cargo build --release
```

The exe lands in `target\release\niriwin.exe`.
`build.bat` does the same build, checks that the right linker is on `PATH`, offers to stop a running NiriWin (which holds its own exe open), copies the exe to `dist\` and starts it from there. Its `data\` folder is then `dist\data\`.

For the smallest and fastest exe, use the shipping profile:

```powershell
cargo build --profile dist
```

## Running

Start `niriwin.exe`.
NiriWin creates a `data\` folder beside the exe, adopts the windows already open, and puts a bar along the top of every monitor and an icon in the notification area.

Only one NiriWin runs per Windows session. Starting a second one does nothing.

To start NiriWin with Windows, tick **Start with Windows** in the tray menu. This puts one shortcut, `NiriWin.lnk`, in your Startup folder; it is the only file NiriWin writes outside its own folder.

To quit, choose **Exit** in the tray menu or press `Win+Shift+E`.
On a clean exit every window is put back on its monitor.

## First steps

The default bindings are built on Win:

| Keys | Action |
|---|---|
| `Win+Left` / `Win+Right` | Focus the column to the left / right |
| `Win+Shift+Left` / `Win+Shift+Right` | Move the column left / right |
| `Win+PageUp` / `Win+PageDown` | Focus the window above / below in the column |
| `Win+Up` / `Win+Down` | Workspace above / below |
| `Win+1` … `Win+0` | Workspace 1 … 10 |
| `Win+T` / `Win+Shift+T` | Make the column wider / narrower |
| `Win+Comma` / `Win+Period` | Pull the window from the left / right column into this one |
| `Win+W` | Toggle tabs for the column |
| `Win+F` | Float or tile the window |
| `Win+A` | Overview |
| `Win+Shift+Q` | Close the window |
| `Ctrl+Alt+Shift+Esc` | Emergency exit |

The rule behind them: **Win** moves focus, **Win+Shift** carries the column, **Ctrl+Win** carries a single window.

Hold Win (or Win+Shift, or Ctrl+Win) for a moment and the [chord sheet](./KeyTips-and-Chord-Sheet.md) lists every binding for that set of modifiers.
The full list is in [Key Bindings](./Configuration-Key-Bindings.md).

These chords are taken away from applications while NiriWin runs; `Win+Left` no longer means Back in a browser, for example.
You can rebind any of them, [move the scheme to Alt](./Configuration-Key-Bindings.md#using-alt-instead-of-win), or hand the keys back to one program with a [window rule](./Configuration-Window-Rules.md) (`inhibit-binds = true`).

With the mouse, hold **Win** and:

- drag with the left button to move a window,
- drag with the right button to resize it,
- turn the wheel to switch workspaces, or tilt it to move along the strip.

Push the pointer into the top-left corner of a screen to open the overview.

[![Moving focus along the strip](../media/01-strip.gif)](../media/01-strip.mp4)

[![Cycling column widths](../media/02-widths.gif)](../media/02-widths.mp4)

[![Moving columns](../media/03-move-columns.gif)](../media/03-move-columns.mp4)

[![Stacking windows in a column](../media/04-stacks.gif)](../media/04-stacks.mp4)

## The model in one paragraph

Each workspace is a strip of **columns** that extends to the right without end. A lone window is a column of one; a column can hold several windows stacked vertically, sharing its width. The monitor shows a **viewport** onto the strip that scrolls to keep the focused column in view. Columns outside the viewport are parked just past the edge of the desktop: they are still real windows, still in the taskbar and Alt+Tab. Opening a window adds a column and never resizes the others.

## Configuring

Open **Settings** from the tray menu. Changes apply live; **Apply** or **Save & Close** writes them to `data\niriwin.toml`.
You can also edit that file by hand: see [Configuration: Introduction](./Configuration-Introduction.md).
