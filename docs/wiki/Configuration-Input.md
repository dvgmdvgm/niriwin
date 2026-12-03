# Configuration: Input

```toml
[keyboard]
mask-vk = 0xE8
keytip-alphabet = "asdghklqwertyuiopzxcvbnmfj"
chord-sheet = true

[mouse]
mod = "win"
px-per-unit = 1.0

[experimental]
native-resize = false
```

The values above are the defaults.

## `[keyboard]`

### `mask-vk`

When NiriWin swallows a chord with Win or Alt, Windows would see the modifier go down and up with nothing in between, and open the Start menu or the window's menu bar.
To prevent that, NiriWin taps a spare key between the two. `mask-vk` is that key's virtual-key code, from `0` to `255`; the default `0xE8` is unassigned.

Change it only if a program on your machine reacts to `0xE8`. The masking key itself can never be used in a binding.

### `keytip-alphabet`

The letters [KeyTips](./KeyTips-and-Chord-Sheet.md) are spelled with, most comfortable first.
ASCII letters and digits only; case and repeats are ignored; at least two different characters, or the value is skipped.

### `chord-sheet`

Show the [chord sheet](./KeyTips-and-Chord-Sheet.md) while you hold a modifier. The 400 ms delay is fixed.

## `[mouse]`

### `mod`

The modifier held for [mouse gestures](./Mouse-and-Gestures.md): `"win"` (also `"super"`, `"meta"`), `"ctrl"` (`"control"`), `"alt"`, `"shift"`, or `"none"` to switch mouse gestures off entirely.

### `px-per-unit`

How far the strip moves per unit of smooth (precision touchpad) horizontal scrolling. Any number above 0; the settings window offers 0.1 to 5.
A notched wheel always moves one column per notch.

## `[experimental]`

### `native-resize`

When `true`, dragging a tiled window's own border resizes its column. By default NiriWin treats such a drag as the window resisting its place and puts it back.
