//! Entry point: arguments, single instance, wiring. No decisions live here.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use niriwin::shell::{corners, curtain, gpu, icon_font, lifecycle, log, monitors, pump, tray, watchdog, win};

fn main() {
    // Must precede every geometry read in the process (issue 04).
    let dpi_ok = win::set_dpi_awareness_v2();

    // `--watchdog <pid>`: the same exe, watching the process that spawned it.
    let args: Vec<String> = std::env::args().collect();
    let parent_pid = args
        .iter()
        .position(|a| a == "--watchdog")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse::<u32>().ok());
    let dir = log::data_dir();
    let tag = if parent_pid.is_some() { "watchdog" } else { "manager" };
    // Rotation happens here and nowhere else: one shot, in the manager, **before the
    // first `Log::open` of the process**. The watchdog never rotates - it would rename
    // the file out from under the manager's live descriptor (issue 10).
    if parent_pid.is_none() {
        log::rotate(&dir);
        niriwin::shell::picture::sweep(&[]);
    }
    // Before the renderer, the two hook threads and the pump exist - each of which dies
    // silently on a panic and takes a whole surface of the program with it.
    log::install_panic_hook(&dir, tag);
    let mut log = log::Log::open(&dir, tag);

    if let Some(pid) = parent_pid {
        watchdog::run(pid, log);
        return;
    }

    // The mutex, with the one wait an intentional restart needs: the predecessor lets
    // go only after it has launched us, so a successor that tried once would die on the
    // handover it was started to perform (ticket 39).
    let _instance = match tray::acquire_instance(&dir) {
        Some(guard) => guard,
        None => {
            log.line("instance: another NiriWin holds the single-instance mutex; exiting");
            std::process::exit(1);
        }
    };

    let reader = win::Reader::new();
    // The program's version rides the start line: with an append-only config there is
    // no `schema = N` to read, so provenance is what the log itself says (issue 04).
    log.line(&format!(
        "start: NiriWin {}; dpi-aware-v2={} elevated={} data={}",
        env!("CARGO_PKG_VERSION"),
        dpi_ok,
        reader.self_elevated(),
        dir.display()
    ));
    for m in monitors::enumerate() {
        log.line(&format!(
            "monitor {} {} key={} dpi={} bounds=({},{})-({},{}) work=({},{})-({},{}){}",
            m.id,
            m.device,
            m.key.as_deref().unwrap_or("-"),
            m.dpi,
            m.bounds.left,
            m.bounds.top,
            m.bounds.right,
            m.bounds.bottom,
            m.work_area.left,
            m.work_area.top,
            m.work_area.right,
            m.work_area.bottom,
            if m.primary { " primary" } else { "" }
        ));
    }

    // The icon font, resolved once and independent of the GPU: Segoe Fluent Icons on
    // Windows 11, Segoe MDL2 Assets on Windows 10 2004+, chosen by asking DirectWrite
    // rather than the OS version (issue `18`). Both missing is a broken Windows, not an
    // old one, and gets the same refusal as a missing D3D11 device, below.
    match icon_font::resolve() {
        Ok(family) => log.line(&format!("icon font: {family}")),
        Err(e) => {
            log.line(&format!("icon font: neither family usable: {e}"));
            icon_font::refuse_to_start(&dir, &e);
        }
    }

    // Hardware D3D11 or nothing, and decided **before** a single window is touched:
    // a manager that cannot animate must fail at startup, not at the first scroll
    // (user story 53). There is no WARP fallback anywhere in the program.
    // Before the first overlay exists, so no ring of ours lies on the pixels it reads.
    log.line(&format!("window corners: {}", corners::sense()));
    match curtain::start(dir.clone()) {
        Ok(priority) => log.line(&format!("gpu: hardware D3D11 + DirectComposition up; renderer thread running; {priority}")),
        Err(e) => {
            log.line(&format!("gpu: no hardware D3D11 device: {e}"));
            gpu::refuse_to_start(&dir, &e);
        }
    }

    // The safety net, before a single window is moved: the watchdog that brings
    // everything back if we die, the window that hears the session end, and one
    // stateless scan for whatever a previous run left off the desktop (issue 11 §2).
    // On this thread, which is the one that pumps.
    niriwin::shell::menu::prepare();
    lifecycle::spawn_watchdog();
    lifecycle::install_session_window(&mut log);
    tray::install(&mut log);
    niriwin::shell::seam::uncut_recorded();
    lifecycle::rescue_scan(&mut log);

    niriwin::shell::swift_thread();
    // Everything from here is the event loop: domain events in, placement intents out.
    pump::run(log, dir);
}
