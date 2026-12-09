# Configuration: Animations

Every movement in NiriWin is a spring. There are three movements, each with its own settings:

| Movement | What it animates |
|---|---|
| `strip` | Movement along the strip: scrolling, width changes, columns appearing and leaving |
| `workspace` | Switching workspaces |
| `overview` | Opening and closing the overview |

```toml
[animations]
respect-system-animation-setting = true
strip = { speed = 1.0, bounce = 0.0, enabled = true }
workspace = { speed = 1.0, bounce = 0.0, enabled = true }
overview = { speed = 1.0, bounce = 0.0, enabled = true }
```

The values above are the defaults. You can also write each movement as its own table, `[animations.strip]`.

| Key | Range | Description |
|---|---|---|
| `speed` | 0.25 to 4.0 | How fast the spring moves |
| `bounce` | 0.0 to 1.0 | How far it overshoots before settling; `0` never overshoots |
| `enabled` | `true` / `false` | Animate this movement at all |

A value out of range is named in the log and the default stays.

### `scale`

`[animations] scale = 1.0`: the one scale of every animation in the program, the shell's drawers included. `0` is no motion. (An old `[frame] anim-scale` is read into it.)

### `respect-system-animation-setting`

When `true`, NiriWin switches every animation off while Windows is set to reduce motion (Settings → Accessibility → Visual effects → Animation effects).

## Presets

The settings window offers five:

| Preset | Settings |
|---|---|
| No motion | `enabled = false` on all three |
| Normal | `speed = 1.0`, `bounce = 0.0` |
| Fast | `speed = 2.0` |
| Springy | `speed = 1.2`, `bounce = 0.6` |
| macOS | each movement its own: `strip` `speed = 0.6`, `bounce = 0.3`; `workspace` `speed = 0.5`, `bounce = 0.0`; `overview` `speed = 0.7`, `bounce = 0.35` |

## What follows what

The bar, the tab strip, the focus ring and the overview follow the movement that caused them: switching off `workspace` also stops the bar's highlight from sliding.

While real windows move, NiriWin covers them with a GPU-drawn picture and lifts it once the windows have arrived, so the motion stays smooth even when programs are slow to repaint.

There are no easing curves or durations in milliseconds; the spring settles when it settles.
