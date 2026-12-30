# Development: Developing NiriWin

## Toolchain

- Rust 1.97 or later, with the MSVC target.
- Build and test **from PowerShell or cmd**, not Git Bash: Git's coreutils ship a `link` that shadows MSVC's `link.exe`.
- The CRT is linked statically (`.cargo/config.toml`), so the exe needs no Visual C++ redistributable.
- Slint is pinned at exactly `1.18.1`. `slint`, `slint-build` and `i-slint-backend-testing` move together, and only on purpose.

## Building

| Command | Result |
|---|---|
| `cargo build --release` | The everyday build: optimised, incremental, a few seconds per edit |
| `build.bat` | The same, plus a linker check, an offer to stop a running NiriWin, and a copy of the exe to `dist\`, started from there |
| `cargo build --profile dist` | The shipping build: fat LTO and one codegen unit, slower to build, fastest to run |

A running NiriWin holds its own exe open; stop it before rebuilding.
The first build compiles the whole `windows` crate and takes a while.

## Testing

```powershell
cargo test                       # the full suite
cargo test --test it column::    # one test file (each tests/*.rs is a module of the one binary `it`)
cargo test --test it config_ui:: # the settings window, headless
```

Most tests drive the model in `src/model/` without a desktop. The settings window is tested headless through Slint's testing backend; `build.rs` compiles Slint element debug info into dev and test builds for that.
Every test process runs itself again on a private desktop nobody sees (`tests/headless/mod.rs`), so no window, focus change or cursor movement reaches the one you use, and the clipboard is closed to it. Volume, microphone level and monitor brightness are read before the tests and put back after them, also after a crash; a change you make to them during the run is put back too.
A new `[[test]]` binary must declare `mod headless;`. Only `keytip_live` (ignored by default) reads the live desktop: set `NIRIWIN_TEST_DESKTOP=live` for it.

## Layout of the source

| Path | Contents |
|---|---|
| `src/model/` | The window-management model: strip, columns, workspaces, rules, config, input, overview. No Win32. |
| `src/shell/` | Everything that talks to Windows: hooks, window placement, the GPU renderer, the bar, the tray, the watchdog |
| `src/shell/config_ui/`, `ui/*.slint` | The settings window |
| `tests/` | Integration tests, one file per subject |

## Debugging

- `data\niriwin.log` records starts, monitors, config problems, refusals and failures; both NiriWin and the watchdog write to it.
- **Dump refusals** in the tray menu lists every window NiriWin chose not to manage and why.
- If NiriWin gets stuck, `Ctrl+Alt+Shift+Esc` ends it and restores the windows.

## How work is organised

Changes are made test-first: a failing test, then the code that makes it pass, then a review.
