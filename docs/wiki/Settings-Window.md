# Settings Window

Open it with **Settings** in the tray menu. Opening it again brings the same window to the front.

Every change applies **live**, as you make it.
The buttons at the bottom decide what happens to the file:

| Button | Result |
|---|---|
| **Apply** | Write the changes to `data\niriwin.toml` and keep the window open |
| **Save & Close** | Write and close |
| **Cancel** | Go back to the last saved state |

A status line shows what is still unsaved. A setting that NiriWin only reads at startup says so where you edit it.

Saving changes only the keys you touched: your comments, order and spacing in `niriwin.toml` stay as they were.
Window rules are saved to their own file, `data\rules.toml`.

While the settings window is in front, NiriWin's own chords do nothing, so you can type in it.

[![Changing settings with live preview](../media/14-settings.gif)](../media/14-settings.mp4)

## Tabs

| Tab | What is on it |
|---|---|
| **Layout** | The strip, columns, floating windows, named workspaces and columns |
| **Appearance** | Presets (palette, density, motion), colours, focus ring and tab strip, top bar, animations |
| **Input** | Mouse and keyboard, chord sheet, and an Advanced fold: the masking key and native frame resize |
| **Overview** | Zoom and the niri compatibility switches |
| **Content drag** | The shelf switch and how dragged items are helped |
| **Shell** | The skin; the [builder](./Configuration-Shell.md#the-builder) of edges, widgets and drawers; the style, the behaviour and the contents of the dashboard and tray |
| **Shelf** | The Shelf button and clipboard history |
| **Bindings** | Every action and its chord |
| **Rules** | Window rules |
| **Program** | Start with Windows, the log, the refusal dump, the icon font in use |

Each tab keeps its scroll position and drafts when you switch away.

## Presets

The Appearance tab offers one-click presets:

- **Palette**: Native, Nord, Gruvbox, Catppuccin Mocha, Tokyo Night, Solarized Light, or *From wallpaper*.
- **Density**: Compact, Normal, Spacious (gaps, margins, ring, tab strip and bar together).
- **Motion**: No motion, Normal, Fast, Springy, macOS.

## Bindings

A list of every action with a filter.
To change a chord, choose **Record** and press the chord. The recorder sits in NiriWin's keyboard hook, so it can capture Win chords too; `Esc` cancels.
Recording a chord that another action holds moves it to this one.
The recorder never refuses a chord, but tells you when it belongs to Windows (any Win chord, Alt+Tab, Alt+F4…) or cannot be reached at all (Win+L, Ctrl+Alt+Del).

## Rules

A numbered list of window rules, top first. Drag a rule, or use the keyboard, to reorder. Rules that share a name are shown as a group.

- **Pick Window** turns the pointer into a crosshair. Click any window to see its program, class and title, which rule already catches it, and to create a rule for it.
- **From a window** on a rule adds conditions taken from a window you pick.
- **Copy as TOML** puts the rule on the clipboard in config syntax.

See [Window Rules](./Configuration-Window-Rules.md) for what a rule can do.
