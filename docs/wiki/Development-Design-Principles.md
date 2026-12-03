# Development: Design Principles

These are the rules the code is held to.

1. **One exe, nothing outside its folder.** NiriWin is a single statically linked `niriwin.exe` with no runtime dependencies. Everything it keeps is in `data\` beside it. It writes nothing to the registry or the user profile; the only exception is the Startup shortcut, made on request.

2. **The model places, reality exists.** The model is the only author of placement: which columns exist, their order and widths, which window sits where. It is never corrected by looking at the desktop; the desktop is corrected to match it. Reality (Windows and the programs) is the only author of existence and a window's own state: whether it is alive, its title, whether the user minimised it. A size a window will not go below is a fact of reality, not a fight.

3. **The model never touches Win32.** Everything under `src/model/` is plain Rust and never uses the `windows` crate; Win32 lives only in `src/shell/`. This keeps the model testable without a desktop: most of the test suite drives it with events and checks the placements it asks for.

4. **Opening a window never resizes the others.** As in niri.

5. **Never lose a window.** Every temporary change NiriWin makes to someone else's window (moving it off screen, making it translucent, cutting it at a monitor seam) is recorded in `data\`, so the watchdog can undo it after a crash. The emergency exit lives in a separate process for the same reason.

6. **Ask Windows politely.** Close and minimise are requests the program may decline. Keyboard and mouse events are only taken while a NiriWin modifier is held; everything else reaches the program untouched.

7. **Do not guess.** Where Windows gives no certain signal (the start of a drag-and-drop, the meaning of a window that has no frame) NiriWin acts only when it knows, or on an explicit setting that is off by default.

8. **A bad config costs one key, not the session.** Unknown or invalid settings are logged and skipped. Config keys are never renamed or given a new meaning; withdrawn ones are reported as retired with their replacement.

9. **One scene.** The strip is the overview at zoom 1 with one row: they share one projection, one drag-and-drop machine and one renderer, so a change in behaviour lands in both at once.

10. **Follow niri.** Action names, config names and defaults follow niri wherever Windows has an equivalent. Where NiriWin departs (ten fixed workspaces, a shrinking drag thumbnail) the reason is written down.
