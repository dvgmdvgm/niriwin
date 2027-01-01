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

The pointer on a program's icon among the workspaces is answered by each skin in its own way. Programs keep the colours of their icons under every skin; only tray icons are redrawn where they could not be read.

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
| `style` | `tile` (default), `windows`, `dock`, `line` | A filled tile; Windows 11's short pill under the icon; a dock's bare icons, a dot for each window; a line along the foot |
| `icon-size` | 12 to 48 px, default 17 | The icon's side, as much of it as the band holds |
| `spacing` | 0 to 24 px, default 0 | Added between two tasks |
| `zoom` | 100 to 200 %, default 100 | How large the icon under the pointer grows, its neighbours a little |
| `lively` | `true` (default), `false` | Tasks come, change places and light up in motion; an icon hops while its program starts |
| `attention` | `glow` (default), `bounce`, `still` | How a program that wants you says so |
| `minimized` | `veil` (default), `small`, `hide` | The task of a minimized window: dimmed, small, or not listed |
| `sound` | `true` (default), `false` | A mark on a program that is making a sound, another on a muted one |
| `preview` | `all` (default), `groups`, `none`, `tools` | What a resting pointer shows: the windows of every task live, of programs with several windows only, nothing, or the program's tools alone |
| `on-right` | `menu` (default), `close`, `minimize`, `mute` | A right click: the task's menu, or one thing at once. With `Shift` held it is always the menu |
| `on-active` | `minimize` (default), `cycle`, `nothing` | A click on the task that is in front |
| `on-group` | `last` (default), `cycle`, `panel` | A click on a program with several windows: the last one used, each in turn, or their previews |
| `on-middle` | `new` (default), `close`, `minimize` | A middle click |
| `on-wheel` | `cycle` (default), `volume`, `nothing` | The wheel: the program's windows in turn, or how loud the program is |
| `pinned` | a list of executable paths | Programs listed first, which launch on a click when they are not running. Absent: none |

**Tools of the program.** Each stands under a resting pointer (`hover`), in the task's menu (`menu`), in `both`, or in `none`:

| Key | Default | What it does |
|---|---|---|
| `tool-volume` | `both` | The program's own volume and mute (while it has a sound) |
| `tool-quiet` | `both` | **Do not disturb**: its task does not flash and its tray icon's messages are not shown. What a program shows through Windows' own notifications is Windows' to switch: **Program > Windows notifications** in the menu opens that page |
| `tool-hush` | `both` | **Mute in the background**: it is heard only while it is in front |
| `tool-focus` | `menu` | **Quiet the rest while in front**: Windows' Do not disturb is on while the program is in front, and as it was afterwards |
| `tool-awake` | `menu` | **Keep the screen on** while it runs |
| `tool-eco` | `menu` | **Save power in the background**: Windows' efficiency mode while it is not in front |
| `tool-output` | `menu` (or `none`) | **Sound goes to**: an output of its own, which Windows remembers |
| `tool-power` | `menu` (or `none`) | The [power mode while the program runs](#what-goes-by-itself) |

What is switched there is kept for the program, whichever widget it was switched on: see [`program-habits`](#what-goes-by-itself).

```toml
{ kind = "tasks", zone = "center", label = "icon-title", scope = "workspace", item-width = 160, progress = "ring", pinned = ['C:\Windows\explorer.exe'] }
```

Two Tasks widgets are two instances, with their own settings and pins. The widget takes the usual `look` overrides.
Progress shows on the task as the application reports it: yellow when paused, red on error, a running bar when indeterminate. A window that flashes for attention makes its task glow in the accent until the window is focused; an application's overlay badge is drawn in the corner of the icon. A program with several windows shows the most urgent state of them.
When the tasks do not fit, titles drop to icons first, then the rest go into a **+N** cell; a click on it lists them.

What the widget does with the mouse, unless the widget binds that button itself (a `left`, `right`, `middle`, `wheel-up` or `wheel-down` key of the widget wins):

| Input | Does |
|---|---|
| Left click | Lands on the task's last-used window (its workspace and column) and restores it if minimized. On the focused window: minimizes it. On a pinned program that is not running: launches it. For an unmanaged window: brings it to the front |
| Hover (after the hover delay) | The panel of live thumbnails of the program's windows: a click lands on the window, the cross or a middle click closes it. Under them: the program's own volume and mute, a new window, the pin, close all, and its [tools](#tasks). With `open = "click"` a program with several windows opens it on a click instead |
| Middle click (`on-middle`) | Starts a new instance of the program (nothing for a program with no launchable identity) |
| Right click (`on-right`) | The task's [menu](#menus): the program's tools, move to workspace 1..10 (managed windows only), minimize or restore, a new window (also as administrator), pin / unpin, the file's folder, end task, close window, close all windows of the program |
| Wheel (`on-wheel`) | Lands on the program's next / previous window in last-used order |
| Drag onto another place of the widget | Pins the program there |
| Drag onto a Workspaces pill | Moves the task's last-used window to that workspace; a thumbnail moves exactly its window. The pill may be on another monitor. Unmanaged windows cannot be sent there |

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
| `hover-grace` (in `[shell]`) | 0 to 5000 (ms), default 300 | How long what the pointer opened stays when the pointer has left it |

What the pointer opened does not go while the pointer comes nearer to it, crosses the strip between it and its band, holds one of its sliders, or is on a menu of one of its things. A click on the widget keeps the panel open until the next click on it or outside. Four times the grace holds once something in it was pressed.

```toml
[shell]
hover-delay = 250
dashboard-trigger = "area"
dashboard-trigger-area = [400, 600]
dashboard-hover-delay = 0
```

An old file without trigger keys reads as `span`; nothing is written until you change it.

## Quick settings

A click on a tile is its switch; the small arrow at its end opens a page under the tiles.

| Page | What it does |
|---|---|
| The output's row | Choose where the sound goes; the volume and mute of every program with a sound |
| Wi-Fi | The networks in range: join a saved or an open one, type the password of a new one, leave the one you are on. With Windows' location off: the saved ones, and a button to Windows' own list |
| Bluetooth | The devices in range, looked for while the page is open: press one to pair with it. Connect or let go a paired headset or speaker |
| Night light, Do not disturb | When they go on by themselves |
| Power plan | The power mode now, at the plug, on the battery and while a program runs; the plan |

The pencil in the corner chooses the tiles, in the order they are switched on. In the file: `quick-tiles` in `[shell]`, a list of `wifi`, `bluetooth`, `night-light`, `dnd`, `power`, `keep-awake`, `game-mode`, `mic`, `screenshot`, `project`, `cast`, `lock`.

**Windows 11 24H2 and later tell no program which networks are in range while location is off** (Settings > Privacy & security > Location). The page says so; joining a saved network works all the same.

**Pausing, skipping and seeking go through Windows' media service** (`NPSMSvc`), which some clean-up tools switch off. The panel says so and has a button that switches it on, as administrator, after Windows has asked. Without it only the volume can be worked.

A password goes to Windows, which keeps it as it keeps every network's; NiriWin writes it nowhere. A network that does not let us in is forgotten again.

The other panels: the **system monitor** has a graph and the busiest programs (press one twice to end it), the **calendar** a timer, **media** a line to press or drag for another place in the track, the volume of the program that plays and of everything, **power** shut down and hibernate.

## Menus

Every menu of the shell is drawn by the skin that is on: a task's, the list behind **+N**, NiriWin's own in the tray, and the menus of other programs' tray icons. They open off the band they were asked on.

- **On a band, or a widget with no menu of its own**, a right click opens the desk's menu: volume, brightness, Do not disturb, Night light, the screen kept on, the skin (the menu changes its clothes where it stands), the overview, the settings. An action bound to the right button of the widget or its [zone](#zone-bindings) wins.
- **On another program's tray icon** its own menu is read and shown in the skin, whichever button opens it. With `Shift` held the program's own menu opens; so does the menu of a program that draws it itself and cannot be read.
- Switches, sliders and choices keep the menu open; everything else closes it.
- Keyboard: arrows, `Enter`, `Home`, `End`, a first letter; left and right move a slider or a choice and open or leave a page; `Esc` goes back a page, then closes. The wheel over a slider moves it.

## What goes by itself

Keys of `[shell]`, also on **Settings > Shell > Behaviour > By itself**.

| Key | Values | Meaning |
|---|---|---|
| `night-light-hours` | `""` (default), `sunset`, `22:00-07:00` | When Night light is on. `sunset` goes by the weather's sunset and sunrise, 20:00 to 07:00 without them |
| `quiet-hours` | the same | When Do not disturb is on |
| `power-plugged`, `power-battery` | `leave` (default), `efficiency`, `balanced`, `performance` | The power mode at the plug and on the battery |
| `power-programs` | `["game.exe=performance"]` | The mode while a program runs; of two the higher. When the last one ends the mode is what it was |
| `program-habits` | `["chat.exe=quiet+hush", "game.exe=focus"]` | How a program is held: `quiet`, `hush`, `focus`, `awake`, `eco`, as the [tools of its task](#tasks) switch them. NiriWin gives everything back when it exits. A mute a person set or took off is left alone |

A switch is thrown when its rule changes its mind and at no other time: what you set by hand in between stays.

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
A drawer holds the same things under every skin: a skin only draws them its own way.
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
