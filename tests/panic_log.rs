//! **A panic that nobody sees is a window that freezes for no reason.** In release this
//! is a `windows` subsystem binary with nowhere for `stderr` to go, and a panicking
//! renderer or pump thread simply stops - no frame, no click, no line. The hook is what
//! makes that failure name itself, so this is the one thing about it worth asserting:
//! the message and the source location reach the log, from a thread that is not `main`.

use niriwin::shell::log;

#[test]
fn a_panic_on_any_thread_names_itself_in_the_log() {
    let dir = std::env::temp_dir().join(format!("niriwin-panic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(log::FILE);
    let _ = std::fs::remove_file(&path);

    log::install_panic_hook(&dir, "test");
    // Joined, so the panic has certainly been through the hook before the file is read.
    let fell_over = std::thread::spawn(|| panic!("the renderer fell over")).join();
    assert!(fell_over.is_err());

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("panic: the renderer fell over"), "{text}");
    assert!(text.contains("panic_log.rs:"), "{text}");
    let _ = std::fs::remove_file(&path);
}
