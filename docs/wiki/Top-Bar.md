# Top Bar

Every monitor has a bar along its top edge.
It takes real space, like the taskbar does: maximised and snapped windows see a smaller work area and never go under it.
It can also [hide itself](#hiding-the-bar), and then it takes none.

## What it shows

- **Ten workspace pills**, one per workspace. A pill shows the number, and the name of a [named workspace](./Configuration-Named-Workspaces.md) (`3 · web`). The pill of the workspace on screen is in the accent colour.
- **Program icons** inside each pill, one per column. The workspace on screen shows all of them; the others show their first five and fade out. A column with several windows carries a small count.
- **Floating windows** of the workspace on screen, as a row of icons.
- **The layer indicator**, lit when the [floating layer](./Floating-Windows.md) is sunken.
- **The Shelf button**, when the [shelf](./Shelf-and-Content-Drag.md) is switched on.
- **A clock**, in your Windows time format, updated once a minute.
- **A warning glyph** in the alarm colour when NiriWin cannot hear the keyboard because an elevated window is in front (see [FAQ](./FAQ.md)).

## Clicking

| Click on | Result |
|---|---|
| A pill | Go to that workspace |
| A program icon | Go to that window |
| A floating window icon | Go to that floating window |
| The layer indicator | Sink or raise the floating layer |
| The Shelf button | Open or close the shelf panel |

The bar stays visible and clickable in the [overview](./Overview.md).
A fullscreen program covers the bar, but its space stays reserved.

## Settings

```toml
[shell.top]
state = "band"   # "off" removes the bar from every monitor
thickness = 32   # logical pixels; absent: the preset's own
auto-hide = true # off the screen until the pointer rests at the top; absent: false
```

The bar is the top edge's widgets; the full form, with the widgets' variants and overrides, is on the [Shell](./Configuration-Shell.md) page.

### Hiding the bar

If your monitor can burn in, or you want the space, there are two ways, both in the settings window under **Shell**, beside the top edge:

- **Auto-hide** slides the bar off the screen. Rest the pointer at the top of the screen and it comes back over your windows; move away and it goes. While hidden not a pixel of it is left. The [Shell](./Configuration-Shell.md#auto-hide) page says how it behaves with panels, fullscreen programs and several monitors.
- **off** removes it for good.

### Style

The look is a preset (`amber`, `islands`, `glass`, `mono`, `rail`) in `[shell.tokens]`, with any token written beside it overriding the preset.
A widget may override some tokens for itself (`look = { ... }`); which ones is listed on the [Shell](./Configuration-Shell.md#overrides-look) page.

Turning the bar off (not hiding it) also turns off the help NiriWin gives a content drag, which starts when the dragged item enters the bar.
Colours come from the [palette](./Configuration-Appearance.md).
