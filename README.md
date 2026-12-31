<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/cover/hero-dark.png">
  <img alt="NiriWin — scrollable tiling for Windows" src="assets/cover/hero-light.png" width="100%">
</picture>

<p align="center">A scrollable-tiling window manager for Windows.</p>
<p align="center">
    <a href="docs/wiki/Getting-Started.md">Getting Started</a> | <a href="docs/wiki/Configuration-Introduction.md">Configuration</a> | <a href="docs/wiki/_Sidebar.md">Wiki</a> | <a href="#support">Support</a>
</p>

[![Snapping squeezes every window; NiriWin puts them on an endless strip](docs/media/00-how.gif)](docs/media/00-how.mp4)

## About

Windows are arranged in columns on an infinite strip going to the right.
Opening a new window never causes existing windows to resize.

Every monitor has its own separate window strip.
Windows can never "overflow" onto an adjacent monitor.

Every monitor has ten workspaces, stacked vertically, and every one of them is always there.
Each workspace has its own strip of columns; switching workspaces scrolls the whole screen up or down.

NiriWin brings the model of [niri](https://github.com/niri-wm/niri) to Windows.
It is not a compositor: it arranges the real top-level windows of real programs, and Windows keeps drawing them.
Columns scrolled out of view are parked past the edge of the desktop, so they stay in the taskbar and in Alt+Tab.

It is one statically linked `niriwin.exe`.
Everything it keeps lives in a `data\` folder next to the exe; it writes nothing to the registry or to your user profile.
Delete the folder and every trace is gone.

## Seven shells

The bars and panels along the screen edges wear one of seven [skins](docs/wiki/Configuration-Shell.md#skins), and the focus ring, tab strips, overview and settings window follow it.

[![Six of the seven shells](docs/media/16-shells.jpg)](docs/media/16-shells.mp4)

<sub>Drawn by NiriWin's own renderer over stand-in windows and sample readings.</sub>

## In action

[![Moving focus along the strip](docs/media/01-strip.gif)](docs/media/01-strip.mp4)

| | |
|---|---|
| [![The overview](docs/media/07-overview.gif)](docs/media/07-overview.mp4) | [![Floating, moving, resizing and pinning a window](docs/media/08-floating.gif)](docs/media/08-floating.mp4) |
| **Overview**: every workspace on one zoomable canvas | **Floating layer**: Win+drag to move, Win+right-drag to resize |
| [![Stacking windows in a column](docs/media/04-stacks.gif)](docs/media/04-stacks.mp4) | [![Killing NiriWin: windows come back, then the layout returns](docs/media/15-crash.gif)](docs/media/15-crash.mp4) |
| **Stacks**: pull a window into a column and push it out | **Crash-proof**: kill it, every window comes back on screen |

More clips on the wiki pages for each feature.

## Features

- Scrollable tiling: columns of windows on a strip, a viewport that follows focus
- Ten [workspaces](docs/wiki/Workspaces.md) per monitor, with optional names
- [Tabbed columns](docs/wiki/Tabs.md) with a tab strip above the column
- A [floating layer](docs/wiki/Floating-Windows.md) per monitor, with pinned (always-on-top) and sticky windows
- [Overview](docs/wiki/Overview.md): every workspace of every monitor on one zoomable canvas, with drag and drop
- Seven [shells](docs/wiki/Configuration-Shell.md#skins) with a launcher, a dashboard, a volume display and notifications, switched live
- A [top bar](docs/wiki/Top-Bar.md) on every monitor: workspace pills with program icons, floating windows, a clock
- Any edge of the shell can hide itself until the pointer reaches it, or be switched off, for monitors that burn in
- Built for [multiple monitors](docs/wiki/Monitors.md), mixed DPI included; monitors are recognised by their EDID, so workspaces follow the screen after sleep or a re-plug
- [Window rules](docs/wiki/Configuration-Window-Rules.md): open on a workspace or monitor, float, stick, tab together, keep the keyboard for a game
- Spring [animations](docs/wiki/Configuration-Animations.md), drawn on the GPU over the real windows while they move
- [Mouse](docs/wiki/Mouse-and-Gestures.md): Win+drag to move, Win+right-drag to resize, Win+wheel to scroll workspaces and the strip, a hot corner for the overview
- Drag a window by its title bar to drop it into a column, onto the strip or into the floating layer
- [KeyTips](docs/wiki/KeyTips-and-Chord-Sheet.md): letter badges on any program's controls, type the letters to click
- A [chord sheet](docs/wiki/KeyTips-and-Chord-Sheet.md) that shows your bindings while you hold a modifier
- A [shelf](docs/wiki/Shelf-and-Content-Drag.md) for files, text and links you drag onto the bar, with an optional clipboard history
- A [settings window](docs/wiki/Settings-Window.md) with live preview, a chord recorder and a window picker for rules
- A plain [TOML config](docs/wiki/Configuration-Introduction.md); the settings window edits it in place and keeps your comments
- Your layout survives a crash or a restart with administrator rights; a watchdog process puts every window back on screen if NiriWin dies
- An [emergency exit](docs/wiki/Recovery-and-Data.md) chord, Ctrl+Alt+Shift+Esc, that works even when NiriWin is stuck

## Status

NiriWin is in active development and used daily on its author's machine.
The version is 0.5.1. There is no installer: download the zip, unzip it, run `niriwin.exe`.

Windows 11 is the tested platform.
Code paths for Windows 10 (version 2004 or later) exist but have not been tried on a real Windows 10 machine.
A GPU with hardware Direct3D 11 is required.

Some things Windows does not allow, and NiriWin cannot do:

- **Elevated windows.** A program running as administrator cannot be arranged, and no key binding works while it is in front, unless NiriWin itself runs elevated (tray → Restart with administrator rights).
- **Hidden windows keep their last frame.** A window parked off screen is frozen until it comes back; hardware video may come back black for a moment.
- **Fullscreen is a strip column.** A window that goes fullscreen (F11, a player, a borderless game) becomes a column the size of its monitor and scrolls with the strip; `fullscreen-window` (`Ctrl+Win+F`) does it for any window and a second press restores it.
- **Native virtual desktops.** NiriWin lives on the Windows virtual desktop it started on and sleeps on all the others.

See the [FAQ](docs/wiki/FAQ.md) for the rest.

## Getting started

**[Download the latest release](https://github.com/dvgmdvgm/niriwin/releases/latest)**, unzip it anywhere and run `niriwin.exe`.
The exe is not code-signed yet, so SmartScreen may warn you once: More info, then Run anyway.

Or build it yourself from PowerShell (not Git Bash, whose `link` shadows the MSVC linker):

```powershell
cargo build --release
.\target\release\niriwin.exe
```

`build.bat` does the same build, offers to stop a running NiriWin first, then copies the exe to `dist\` and runs it from there.
The default bindings use Win: `Win+Left`/`Win+Right` to move between columns, `Win+Up`/`Win+Down` between workspaces, `Win+A` for the overview.
Hold Win for a moment to see them all.
Read [Getting Started](docs/wiki/Getting-Started.md) next.

## Support

NiriWin is free and MIT-licensed, built by one person in their spare time.
If it makes your day better, a donation keeps it going:

<a href="https://paypal.me/codedagoth"><img alt="Donate with PayPal" src="https://img.shields.io/badge/Donate-PayPal-0070ba?logo=paypal&logoColor=white"></a>

Stars, bug reports and a word to a friend help too.

## Contributing

Issues and pull requests are welcome. Changes are made test-first: a failing test, then the code that makes it pass.
See [Developing NiriWin](docs/wiki/Development-Developing-NiriWin.md) for building and testing.

## Inspiration

NiriWin is a reimplementation of the ideas of [niri](https://github.com/niri-wm/niri) for Windows; its names for actions, config keys and defaults follow niri wherever Windows lets them.
niri, in turn, is inspired by [PaperWM](https://github.com/paperwm/PaperWM).

The shells owe their ideas to people who make Linux desktops beautiful.
The plain shell's frame, drawers and motion follow [caelestia](https://github.com/caelestia-dots/shell).
Notch was inspired by [Ambxst](https://github.com/Axenide/Ambxst), Drops by [mel-edo's awesome-setup](https://github.com/mel-edo/awesome-setup), Showcase by [end4-pC](https://github.com/pctrade/end4-pC), Stickers by [Bruteon](https://github.com/Darkkal44/Bruteon) and Shade by [NAnDoroid](https://github.com/na-ive/nandoroid-shell).

## Tile Scrollably Elsewhere

- [niri](https://github.com/niri-wm/niri): the scrollable-tiling Wayland compositor this project follows.
- [PaperWM](https://github.com/paperwm/PaperWM): the GNOME Shell extension that started it.
- [karousel](https://github.com/peterfajdiga/karousel): scrollable tiling for KDE.
- [PaperWM.spoon](https://github.com/mogenson/PaperWM.spoon): scrollable tiling for macOS, on Hammerspoon.

## License

NiriWin is released under the [MIT License](LICENSE).

The settings window is built with [Slint](https://slint.dev), used under its Royalty-free License.

<a href="https://slint.dev"><img alt="Made with Slint" src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" height="48"></a>
