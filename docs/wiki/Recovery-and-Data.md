# Recovery and the Data Folder

## The watchdog

When NiriWin starts it launches a second copy of itself, `niriwin.exe --watchdog`, that waits and uses no CPU.
If NiriWin exits for any reason (a crash, being killed from Task Manager), the watchdog waits two seconds and then moves every window that was left off screen back onto its monitor.

[![Killing NiriWin: windows come back, then the layout returns](../media/15-crash.gif)](../media/15-crash.mp4)

## Emergency exit

`Ctrl+Alt+Shift+Esc` is registered by the watchdog, not by NiriWin, so it works even when NiriWin has stopped responding or its keyboard hook is gone.
It asks NiriWin to close, waits two seconds, ends it by force if it is still running, and then rescues the windows.
This chord is fixed and cannot be rebound.

The ordinary exit is **Exit** in the tray menu or `Win+Shift+E`.

## Your layout survives a crash

While it runs, NiriWin writes the layout (which window sits in which column, on which workspace and monitor, at what width) to `data\handoff.txt`, at most once a second.
If NiriWin crashes, is killed, or restarts with administrator rights, the next start puts every window back where it was.

The file is deleted on a clean exit, and ignored after a reboot. Floating toggles you made by hand and a sunken floating layer are not kept.

## The tray menu

| Item | Action |
|---|---|
| **Settings** | Open the [settings window](./Settings-Window.md) |
| **Skin** | Choose how the shell looks; the menu changes with it |
| **Start with Windows** | Add or remove the Startup-folder shortcut |
| **Restart with administrator rights** | Restart elevated, after a UAC prompt, keeping the layout |
| **Open log** | Open `data\niriwin.log` |
| **Dump refusals** | Write and open a report of the windows NiriWin chose not to manage, and why |
| **Exit** | Quit cleanly |

The tray icon's tooltip says when NiriWin cannot hear the keyboard or is asleep on another virtual desktop.
The first problem found in your config in a session raises one notification; click it to open the log.

## The data folder

Everything NiriWin keeps is in `data\` beside `niriwin.exe`. Deleting the folder removes every trace.

| File | Contents |
|---|---|
| `niriwin.toml` | Your configuration |
| `rules.toml` | Window rules saved by the settings window |
| `niriwin.log`, `niriwin.log.1` | The log, shared by NiriWin and the watchdog; rolled over at 5 MB when NiriWin starts |
| `handoff.txt` | The layout, for recovery after a crash |
| `look.toml` | The skin and the colours worn now, for other programs that want to look the same; written by NiriWin, changes nothing when edited |
| `icons\` | Cached program icons |
| `clipboard\` | Copied pictures, when clipboard history is on |
| `layered.txt`, `seam-cuts.txt` | Windows NiriWin has changed temporarily, so a crash can undo it |
| `refusals-*.txt` | Reports written by **Dump refusals** |
| `gpu-failure.txt`, `icon-font-failure.txt` | Why NiriWin refused to start, when it did |

Outside the folder there is only the Startup shortcut, and only if you ask for it.
NiriWin never writes to the registry.
