//! **KeyTips' scan, timed on the live desktop** (`.scratch/keytips/spec.md` R7): the same
//! UI Automation scan the chord runs, aimed at every open window on the desktop (the spec
//! names Explorer, a Chromium browser, VS Code and Settings - whichever of them is open is
//! among them), twice each: the second pass shows whether a provider needed waking.
//!
//! Live, so ignored: `$env:NIRIWIN_TEST_DESKTOP='live'; cargo test --test it keytip_live:: -- --ignored --nocapture`
//! (without the variable it sees the empty private desktop of `tests/headless`). It reads
//! windows and clicks nothing.

use std::time::{Duration, Instant};

use niriwin::shell::{keytips, win};

#[test]
#[ignore]
fn scan_times_for_every_open_window() {
    let mut reader = win::Reader::new();
    let mut id = 0;
    for hwnd in win::top_level_windows() {
        let a = reader.read(hwnd);
        if !a.is_open() {
            continue;
        }
        let exe = a.identity.exe.clone().unwrap_or_default();
        let name = exe.rsplit('\\').next().unwrap_or_default().to_string();
        let title = a.identity.title.clone().unwrap_or_default();
        for pass in 1..=2 {
            id += 1;
            let began = Instant::now();
            let roots = keytips::roots(hwnd);
            let at = roots[0].1;
            keytips::scan(id, roots);
            let scan = loop {
                if let Some(s) = keytips::drain().into_iter().find(|s| s.id == id) {
                    break Some(s);
                }
                if began.elapsed() > Duration::from_secs(20) {
                    break None;
                }
                std::thread::sleep(Duration::from_millis(5));
            };
            match scan {
                Some(s) => println!("{name:<26} pass {pass}: {:>5} ms {:>4} targets  at ({:.0},{:.0} {:.0}x{:.0})  {title:.40}", s.ms, s.targets.len(), at.x, at.y, at.w, at.h),
                None => println!("{name:<26} pass {pass}: >20 s, no answer  {title:.50}"),
            }
        }
    }
}
