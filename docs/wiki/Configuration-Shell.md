# Configuration: Shell

The shell is everything NiriWin draws along the screen edges: the bands, the rims, and the drawers that grow out of them. What stands where is yours; one of seven [skins](#skins) says how it looks. The easiest way to arrange it is the [builder](#the-builder) in the settings window.
One section, `[shell]`, holds all of it. A file is written in this form; the old `[bar]` and `[frame]` sections are only read (see [Old files](#old-files)).

```toml
[shell]
skin = "amber"             # amber | glass | notch | drops | showcase | stickers | shade
scale = 1.0
dashboard = true           # a drawer's switch
dashboard-edge = "top"     # the edge it comes out of
dashboard-zone = "center"  # and where on that edge: left | center | right

[shell.top]
state = "band"             # off | rim | band
thickness = 32             # logical pixels, 0 to 120; absent: as the skin is made
auto-hide = false          # true: off the screen until the pointer reaches the edge
widgets = [
  { kind = "workspaces", zone = "left", workspaces = 5 },
  { kind = "clock", zone = "right", look = { active = "fill" } },
]

[shell.tokens]
preset = "amber"
```

## Default and Reset

The default shell is the top edge as a band with the default widgets, the other edges off, no fixed drawers. **Reset arrangement** in the [builder](#the-builder) returns the shell to it.
There are no layouts. An old file's `kind` (`bar`, `frame`, `custom`), `style` and `[shell.layouts.*]` are read once into the one form and never written back (see [Old files](#old-files)).

## Skins

`skin` says how the shell looks, and nothing else: your edges, widgets, drawers and their settings stay the same under every one of them.

| `skin` | What it is |
|---|---|
| `amber` | The plain shell (the default). |
| `glass` | Your edges as floating capsules and panels of liquid glass: soft in the middle, a lens along the rim that bends the desktop under it, with one light running round. What moves behind a panel moves in it. On an empty workspace, a clock of glass over the wallpaper, with the weather, the music, the week and the load on drops below it. |
| `notch` | Black capsules, and in the middle of an edge a notch cut into it. What you ask for grows out of the edge as the same cut. |
| `drops` | Tabs hang from the edges, one to a zone. What you ask for comes away from the tab it stands under as a drop. |
| `showcase` | A round card to each widget. On an empty workspace the desktop is seen through a cut shape among widgets, a shape to each workspace; the cut turns into the panel and the search field, and the volume runs round the screen. |
| `stickers` | Buttons on stickers with an ink outline and a hard shadow; the dashboard is stuck on card by card. By night the paper is dark; the moon in the dashboard turns the page by hand until the next start. |
| `shade` | Words over the wallpaper and black pills. The dashboard and the launcher come with the whole desktop out of focus behind them. |

What `glass`, `showcase` and `shade` show on an empty workspace lies under every window: a floating, sticky or unmanaged window stands over it and is moved as usual. A workspace is empty when no column stands on it.

Set `desk = false` in `[shell]` (**Dressed empty desk** in the builder) to leave an empty workspace bare.

`notch` to `shade` have shapes and colours of their own: of `[shell.tokens]` they take the sizes, `gap`, `icons` and `lowercase`, and a widget's own `look`. An edge without a `thickness` is as thick as the skin is made for; with one, everything on it grows or shrinks to that.

### What else follows the skin

The focus ring, the insertion hint, the tab strips, the overview, the chord sheet, the key tips and the settings window are drawn in the look of the skin that is on, and each skin has its own [window opacity](./Configuration-Layout.md): `inactive-opacity = 90` under `[shell.notch]`. The ring's thickness stays yours (Glass draws it as a tube of coloured glass, half as wide again: a thicker `ring` shows more of the glass). `notch` to `shade` have their own colours for a floating and a sticky window's ring; Amber and Glass use yours.

On `glass`, `shape`, `hairline`, `active`, `pill-radius`, `inactive-fill` and the ground colours of `[shell.tokens]` do nothing; your accent and sizes stay.

Switch in the settings window (**Shell**), in the Actions panel, or with the action [`next-skin`](./Configuration-Key-Bindings.md#system). A choice made on the shell is saved at once, unless the settings window holds unsaved edits.
With animations off nothing travels: what is asked for is there at once.

## Edges

Four tables, `[shell.top]`, `[shell.left]`, `[shell.right]`, `[shell.bottom]` (lower case).

| Key | Values | Meaning |
|---|---|---|
| `state` | `off`, `rim`, `band` | `off`: nothing there. `rim`: a thin strip, no widgets, 10 px unless `thickness` says. `band`: a strip with widgets. |
| `thickness` | 0 to 120 | The edge's thickness in logical pixels. Absent: a rim is 10, the top band is the style's bar height. |
| `auto-hide` | `true`, `false` (default) | The edge stays off the screen until the pointer rests on it. See [Auto-hide](#auto-hide). |
| `widgets` | a list | The widgets on this edge, in order. Absent: the default widgets for that edge. |

"No top bar" is `[shell.top] state = "off"`.
Widgets are laid out horizontally on the top and bottom, vertically on the left and right.
Widgets that do not fit their zone are dropped from the end of the zone into a **+N** pill, which opens a drawer with the hidden ones.

### Auto-hide

For a monitor that can burn in, or for the space:

```toml
[shell.top]
auto-hide = true
```

Or switch on **Auto-hide** beside the edge's off / rim / band in the [builder](#the-builder). It works for a rim and a band, on any edge, in every skin.

- While hidden, nothing of the edge is on the screen: no line, no rim, and clicks at the screen's edge go to your window.
- Rest the pointer on the edge of the screen for the [hover delay](#drawer-triggers-and-the-hover-delay) and it slides out over your windows. It goes when the pointer leaves it, or when the panel you opened from it closes.
- It takes no space: columns use the whole monitor, and nothing moves when it comes and goes.
- The corners of the screen belong to the [hot corner](./Overview.md): 8 pixels at each end of an edge do not bring it out.
- The volume, a message or a panel opened by a chord comes without it.
- A fullscreen program keeps it away. With `[animations] scale = 0` it appears and disappears at once.
- Between two monitors the pointer does not stop at the seam: rest it on the last two pixels of the edge.
- To drop something on the bar or the shelf, hold it at the edge until the bar comes out.
- If you keep Explorer's taskbar and it hides itself too, put NiriWin's edge on another side: on the same one both come out.
- What `glass`, `showcase` and `shade` show on an empty workspace is not a bar and stays. If your screen burns in, take another skin, or keep a window open.

## Widgets

A widget is one entry of an edge's list: an instance, so two Workspaces widgets on two edges are configured independently.

| Key | Meaning |
|---|---|
| `kind` | Required. `workspaces`, `floats`, `layer`, `deaf`, `shelf`, `clock`, `media`, `sysmon`, `keyboard`, `quick-settings`, `actions`, `power`, `custom`, `logo`, `title`, `tray`, `status`, `tasks`, `weather`, `dashboard`, `notifications` |
| `zone` | `left`, `center`, `right` (default `right`) |
| `enabled` | `false` keeps the entry but does not draw it |
| `monitors` | `all`, `primary`, or monitor names |
| `open` | `hover` or `click`: when the widget's panel opens. Absent: the kind's own (the tray and Tasks on hover, the others on click). A hover panel opens after the [hover delay](#drawer-triggers-and-the-hover-delay). |
| `look` | The widget's own style tokens, see below |
| `left`, `right`, `middle`, `wheel-up`, `wheel-down` | An action bound to that input; `""` unbinds it |
| `label`, `icon`, `command` | `custom` kind: the button's text, glyph and command line |
| `label`, `group`, `scope`, `item-width`, `count`, `progress`, `pinned` | `tasks` kind, see [Tasks](#tasks) |

### What a widget shows

Each kind has options of its own. They hold under every skin.

| Kind | Key | Values | Meaning |
|---|---|---|---|
| `workspaces` | `names` | `all` (default), `active`, `none` | On which workspaces the name stands beside the number |
| | `icons` | `all` (default), `active`, `none` | On which workspaces the icons of their programs stand |
| | `workspaces` | 1 to 10 | How many are shown at once |
| `clock` | `date` | `true` / `false` (default) | The day of the week and the date before the time |
| `media` | `cover` | `true` / `false` (default) | The picture of what is playing |
| | `text` | `all` (default), `title`, `none` | The artist and the title, the title alone, or neither |
| `sysmon` | `cpu`, `ram`, `net` | `true` (default) / `false` | Which readings are shown |
| `weather` | `text` | `true` / `false` (default) | The weather in words after the temperature |
| `logo`, `dashboard` | `text` | `true` / `false` (default) | The name beside the icon |
| `tray` | `tray-mode` | `all` (default), `pinned`, `chosen` | Which icons |

`weather`, `dashboard` and `notifications` open the dashboard on a click, `logo` the launcher. For a dock, use `tasks` with pinned programs in the centre of an edge.

A kind's own setting on a widget of another kind is reported in the log, never silently kept.

### Tasks

The `tasks` widget lists running programs in the shell's look; it does what Explorer's taskbar did, for a user who hides it (`hide-taskbar`). Its items are **tasks**: one per program by default (windows grouped by executable, with a window count), or one per window.
It lists the windows Explorer's taskbar would list, managed by NiriWin or not, on the native desktop NiriWin works on. Windows on another native desktop are not listed. The current workspace's tasks are marked, the focused window's task is marked, a minimized window's task is dimmed (like a [minimized tab](./Tabs.md)).
Order: pinned programs first, in pin order (running or not), then the managed windows workspace by workspace and column by column, then the unmanaged ones.

| Key | Values | Meaning |
|---|---|---|
| `label` | `icon` (default), `icon-title` | Only the program's icon, or the icon and the window title (horizontal edges; a vertical edge stacks icons) |
| `group` | `program` (default), `window` | One task per program, or per window |
| `scope` | `workspace`, `monitor` (default), `all` | Which windows: this workspace's, all ten workspaces of the widget's monitor, or every monitor's |
| `item-width` | px, above 0 | A task's maximum width. Absent: the natural width |
| `count` | `true` (default), `false` | Show the number of a program's windows |
| `progress` | `bar` (default), `ring` | How an application's progress is drawn on its task |
| `pinned` | a list of executable paths | Programs listed first, which launch on a click when they are not running. Absent: none |

```toml
{ kind = "tasks", zone = "center", label = "icon-title", scope = "workspace", item-width = 160, progress = "ring", pinned = ['C:\Windows\explorer.exe'] }
```

Two Tasks widgets are two instances, with their own settings and pins. The widget takes the usual `look` overrides.
Progress shows on the task as the application reports it: yellow when paused, red on error, a running bar when indeterminate. A window that flashes for attention makes its task glow in the accent until the window is focused; an application's overlay badge is drawn in the corner of the icon. A program with several windows shows the most urgent state of them.
When the tasks do not fit, titles drop to icons first, then the rest go into the zone's **+N** pill; that pill is painted but does not open a drawer for the Tasks widget.

What the widget does with the mouse, unless the widget binds that button itself (a `left`, `right`, `middle`, `wheel-up` or `wheel-down` key of the widget wins):

| Input | Does |
|---|---|
| Left click | Lands on the task's last-used window (its workspace and column) and restores it if minimized. On the focused window: minimizes it. On a pinned program that is not running: launches it. For an unmanaged window: brings it to the front |
| Hover (after the hover delay) | The panel of live thumbnails of the program's windows; a click on a thumbnail lands on that window. With `open = "click"` the panel opens on a click instead |
| Middle click | Starts a new instance of the program (nothing for a program with no launchable identity) |
| Right click | The task menu: close window, close all windows of the program, pin / unpin, move to workspace 1..10 (managed windows only) |
| Wheel | Lands on the program's next / previous window in last-used order |
| Drag onto a Workspaces pill | Moves the task's last-used window to that workspace; a thumbnail moves exactly its window. The pill may be on another monitor. Unmanaged windows cannot be dragged |

The settings window warns beside `hide-taskbar` when it is on and no enabled Tasks widget is placed, and offers **Add Tasks widget**, which puts one in the centre zone of the bottom edge (turning the edge into a band if it is off).

### Overrides: `look`

A widget's look is the shell's style tokens (`[shell.tokens]`, the preset already folded in) with the widget's `look` on top.
Only these tokens may be overridden:

| Token | Values |
|---|---|
| `active` | `stripe`, `fill`, `underline` |
| `inactive-fill` | `true` / `false` |
| `pill-radius` | 0 to 20 |
| `font` | `ui`, `mono` |
| `font-size` | 0 to 24 |
| `icons` | `glyph`, `text` |
| `lowercase` | `true` / `false` |
| `foreground`, `accent`, `muted` | a colour |

Everything else stays the shell's, because it belongs to the band, not to one widget: `shape`, `material`, `opacity`, `theme`, `padding`, `gap`, `height`, the background and the surface.
A name outside the list, or a value of the wrong kind, is reported in the log and left out.
Resetting a widget in the settings window removes its `look`; "reset widgets" does that for every widget.

## Zone bindings

Each zone (`left`, `center`, `right`) of each edge, band or rim, has five bindings of its own, written in the edge's table as `<zone>-<button>`, the button being `left`, `right`, `middle`, `wheel-up` or `wheel-down`. The value is an [action](./Configuration-Key-Bindings.md#actions); `""` unbinds.

```toml
[shell.bottom]
state = "band"
center-wheel-up = "brightness-up"
center-wheel-down = "brightness-down"
center-middle = "toggle-night-light"
right-middle = "toggle-mute"
```

Defaults, which keep the wheel as it always was: the wheel up / down over any zone of the top and left edges is `volume-up` / `volume-down`, over the bottom and right edges `brightness-up` / `brightness-down`. No other button has a default. On a corner the edge the pointer is on decides.
A widget's own binding wins; a widget without a binding for that button does its own thing, and failing that the zone's binding applies. Over empty space the zone's binding applies.
Choose an empty zone in the [builder](#the-builder) to edit its bindings.

## Drawer triggers and the hover delay

A drawer that opens on hover (`dashboard`, `osd`, `utilities`) opens only when the pointer rests in its **trigger** along its edge, over the empty part of the edge (a widget keeps winning), for the hover delay.

| Key | Values | Meaning |
|---|---|---|
| `<drawer>-trigger` | `span` (default), `zone`, `edge`, `area` | `span`: the drawer's own extent along the edge at rest. `zone`: the third of the edge its `<drawer>-zone` names. `edge`: the whole edge. `area`: the pixels below |
| `<drawer>-trigger-area` | `[offset, length]` | For `area`: logical px from the edge's start (left on top and bottom, top on left and right). Default `[0, 0]` |
| `<drawer>-hover-delay` | 0 to 5000 (ms) | This drawer's own delay. Absent: the shell's |
| `hover-delay` (in `[shell]`) | 0 to 5000 (ms), default 150 | Wait before a hover drawer or a hover widget panel opens |

```toml
[shell]
hover-delay = 250
dashboard-trigger = "area"
dashboard-trigger-area = [400, 600]
dashboard-hover-delay = 0
```

An old file without trigger keys reads as `span`; nothing is written until you change it.

## The builder

**Settings > Shell > Open the builder.** The window grows to nine tenths of the monitor and gives all of it to the arrangement; **Done** or `Esc` brings it back.

- **On top**, the skin. It dresses everything and moves nothing.
- **In the middle**, the monitor as it will look. Every widget is drawn with something in it, also one that is empty on your desktop now. Click a thing to choose it, drag it to another edge or zone, pull an edge's inner border to set its thickness. The chosen drawer, or the chosen widget's panel, is drawn open.
- **Under it**, the *rail*: the chosen edge with a card for each widget and drawer in its three zones. A widget that shows nothing at the moment (Tasks with no windows, the shelf, the deafness warning) has its card like any other, with a word on when it shows. Drag a card to reorder it or into another zone; the cross takes it away. With the keyboard: `Enter` chooses, `Delete` takes away, `Ctrl` and an arrow moves.
- **On the left**, the library of widgets and drawers. Drag one to the picture or the rail, or click it to add it to the chosen place. A placed thing dropped on the library is taken away.
- **On the right**, the settings of what is chosen. A widget has three parts: **Display** (its options and its own look), **Behaviour** (when its panel opens, what each mouse button does) and **Place**. A drawer has its edge, zone and trigger; an empty zone its mouse bindings.

Nothing is saved until **Apply** or **Save & Close**; **Cancel** puts everything back.

## Style tokens: `[shell.tokens]`

`preset` (`amber`, the only one) is the starting set; any token written next to it overrides it.
The tokens are the ones of the [Top Bar](./Top-Bar.md#style).
The preset is read wherever it stands in the table.

## The shell's own settings

These keys sit directly in `[shell]`:

| Key | Meaning |
|---|---|
| `rounding`, `smoothing` | The corner radius and smoothing of the shell's drawers and bands |
| `scale` | Every size of the shell, times the monitor's DPI (0.5 to 2) |
| `win-opens-launcher`, `dangerous-actions`, `hide-taskbar` | Behaviour switches |
| `brightness-schedule`, `brightness-auto` | Brightness by time of day |
| `step` | Percent, 1 to 100 (default 10): what one `volume-up` / `volume-down` / `brightness-up` / `brightness-down` changes |
| `hover-delay` | See [Drawer triggers](#drawer-triggers-and-the-hover-delay) |
| `tray-pinned`, `tray-hidden` | The tray's pinned and hidden icons (executable names, lower case) |

## Drawers

Each drawer has a switch and an edge: `<drawer> = true` and `<drawer>-edge = "top"`. Switched off, it no longer comes by itself or by a key; a button of the shell that stands for it (a search field, a clock) still opens it.
Drawers: `dashboard` (top), `launcher` (bottom), `session` (right), `osd` (right), `notifications` (right), `utilities` (bottom); the edge is where it comes out unless the file says.
A drawer also has a zone on its edge: `<drawer>-zone = "left" | "center" | "right"` (default `center`, so Utilities and Notifications are centred). A drawer a widget opens aligns to that widget instead.
By default no drawer is fixed: only a `true` in the file (or placing it on the monitor mock in the settings window) turns one on.

The dashboard's own settings:

| Key | Meaning |
|---|---|
| `dashboard-units` | `metric` or `imperial` |
| `dashboard-weather-location` | Empty: found automatically |
| `dashboard-avatar` | Empty: the Windows account picture |
| `dashboard-workspaces` | How many workspaces the dashboard's pill shows |

## Animation scale

The one animation scale is `[animations] scale` (default 1.0; 0 is no motion), see [Animations](./Configuration-Animations.md).

## Old files

`[bar]` and `[frame]` are still read, and a save writes the new form. `[shell] kind`, `[shell] style`, `[shell.layouts.<kind>]`, a widget's `variant` and the Frame look's keys (`transparency`, `opacity`, `scheme-source`, `variant`, `mode`) are read and dropped; a file that names a kind and sets no shell keys of its own gets that kind's old edges, widgets and drawer switches once. A key of the new form wins over the old one, wherever the file writes it.

| Old key | Read as |
|---|---|
| `[bar] enabled = false` | `[shell.top] state = "off"` |
| `[bar] height` | `[shell.top] thickness` |
| `[bar] preset` and the tokens | `[shell.tokens]` |
| `[bar] widgets` | the widget list of the edge each entry names (`edge`, default top) |
| `[frame] thickness` | `thickness` of the right and bottom edges |
| `[frame] bar-width` | `thickness` of the left edge |
| `[frame] anim-scale` | `[animations] scale` |
| `[frame] workspaces` | `workspaces` on every Workspaces widget without its own; `dashboard-workspaces` for the dashboard |
| `[frame] tray-mode` | `tray-mode` on every Tray widget without its own |
| `[frame] units`, `weather-location`, `avatar` | `dashboard-units`, `dashboard-weather-location`, `dashboard-avatar` |
| `[frame] dashboard`, `launcher`, ... `= false` | the same switch in `[shell]` |
| every other `[frame]` key | the same key in `[shell]` |
