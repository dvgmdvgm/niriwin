//! `.\data\` and the append-only session log.
//!
//! **No levels and no key registry.** The only reader is a person working one incident,
//! and `INFO`/`WARN` answers none of their questions while forking every call site in
//! the program. A closed list of grep keys was rejected for the same arithmetic: the
//! first cost would be a new subsystem that forgot to register itself. The law is
//! narrower and free - **the first word of a line is the key**, lower case, a subsystem
//! or a verb - and [`diagnostic_line`] is where the model's own statements obey it.
//! The tag slot belongs to the **process**, because two of them write this file.
//!
//! Verbosity is kept in full: a `verbose` knob is off in the moment of the bug that
//! needed it, so growth is answered by [`rotate`] instead. There is no `[diagnostics]`
//! section in the config, and after `verbose` there is nothing left to put in one.
//!
//! Everything the program writes lives next to the exe. Nothing goes to the registry
//! or the user profile - deleting the folder removes every trace.
//!
//! The file is opened in append mode and shared: the watchdog is a second process
//! writing the same log, and on Windows an append-mode write is atomic, so the two
//! interleave by line rather than corrupting each other.
//!
//! That atomicity is per **write call**, not per formatted line, and the difference is
//! not theoretical: `writeln!` with arguments issues one write per fragment, and two
//! writers were observed live producing
//! `03:18:09.4012026-08-22 03:18:09.401 [ [keyboardmanager] ] ...`. So a line is
//! formatted into one string and written once. Every writer in the program - both
//! processes and every thread - goes through this.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::model::intents::Diagnostic;
use crate::model::predicate::RefusalRing;

/// The session log, and the one file it ever rolls into.
pub const FILE: &str = "niriwin.log";
const ROTATED: &str = "niriwin.log.1";

/// Roll at 5 MB. A constant and not a config key: a knob nobody turns is an invitation
/// to a `[diagnostics]` section that has nothing else to hold.
const ROTATE_AT: u64 = 5 * 1024 * 1024;

/// `.\data\` beside the executable, created if missing. Falls back to the current
/// directory only if the exe path cannot be read at all.
pub fn data_dir() -> PathBuf {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.join("data")))
        .unwrap_or_else(|| PathBuf::from("data"));
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Rotation, in **one shot, in `main`, before the first [`Log::open`] of the process**.
///
/// Truncating instead would erase the log of the crash that caused the restart, at the
/// one moment it is the only thing worth having. Rotating inside [`Log::open`] would
/// rename the file under six live descriptors - the hook threads among them - and a
/// descriptor follows the file, not the name, so the session would split across two
/// files with nobody told.
///
/// Two files, maximum. Failure is **silent**: a predecessor that still holds the file
/// during an intentional restart is the ordinary case, and the next clean start rolls it.
pub fn rotate(dir: &Path) {
    let path = dir.join(FILE);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > ROTATE_AT) {
        let _ = std::fs::rename(&path, dir.join(ROTATED));
    }
}

/// One diagnostic as its log line, key first.
///
/// The single place the model's own statements are put into words - the shell owns the
/// wording, because the model has never seen a file name or a window's class. `who` is
/// the identity string for the window the line names, and is ignored by the lines that
/// name none.
pub fn diagnostic_line(d: &Diagnostic, who: &str) -> String {
    match d {
        Diagnostic::Refused { reason, .. } => format!("refuse  {who} because {reason}"),
        // An empty rectangle is "never seen", not a window at the origin of size nothing
        // (audit F-LIFE-7: the line read "last seen at (0,0) 0x0").
        Diagnostic::StruckOut { rect, .. } if rect.w <= 0.0 || rect.h <= 0.0 => {
            format!("struck  {who} out to the floating layer, never seen placed")
        }
        Diagnostic::StruckOut { rect, .. } => format!(
            "struck  {who} out to the floating layer, last seen at ({},{}) {}x{}",
            rect.x, rect.y, rect.w, rect.h
        ),
        Diagnostic::BatchFailed { generation, id } => match id {
            Some(id) => format!("place   failed for {id} in generation {generation}"),
            None => format!("place   batch {generation} failed whole"),
        },
        Diagnostic::Dormant { ours } => match ours {
            true => "desktop: back on the desktop we manage".into(),
            false => "desktop: a foreign native desktop; managing nothing here".into(),
        },
        Diagnostic::NoHardwareDevice => "gpu: no hardware D3D11 device".into(),
        Diagnostic::ConfigIgnored { key } => format!("config: ignored {key}"),
        Diagnostic::ConfigRetired { key, replacement } => {
            format!("config: retired {key}; write {replacement} instead")
        }
        Diagnostic::FloatingLayerSunken { monitor } => {
            format!("floating layer on {monitor} is sunken; its windows sit behind the strip")
        }
        Diagnostic::RuleDropped { key } => {
            format!("rule: dropped whole; its match names {key}, which this version does not know")
        }
        Diagnostic::RuleTargetMissing { target } => {
            format!("rule: {target} names something that is not there")
        }
        Diagnostic::RuleApplied {
            matched, applied, ..
        } => format!("rule: {who} matched {matched}; applied {applied}"),
    }
}

fn stamp() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

/// **A panic nobody sees is a window that freezes for no reason.**
///
/// In release this is a `windows` subsystem binary: `stderr` goes nowhere. A thread that
/// panics just stops - the renderer taking every future frame with it, the pump every
/// future click - and the program looks hung with not one line anywhere saying why. So
/// the log hears about it first. The default hook still runs afterwards, for the debug
/// build, which is a console binary and does print.
///
/// Its own [`Log`], opened per panic rather than shared with `main`'s: the file is append
/// mode and shared by design (see the module note), and a hook that borrowed the
/// manager's handle would have to be told about the two hook threads and the renderer,
/// none of which owns one.
///
/// Installed once, from `main`, before any thread that could panic exists.
pub fn install_panic_hook(dir: &Path, tag: &'static str) {
    let dir = dir.to_path_buf();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let payload = info.payload();
        let what = payload
            .downcast_ref::<&str>()
            .map(|s| (*s).to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "(non-string payload)".to_string());
        let at = info.location().map_or_else(|| "?".to_string(), |l| l.to_string());
        let thread = std::thread::current();
        let who = thread.name().unwrap_or("unnamed").to_string();
        let mut log = Log::open(&dir, tag);
        log.line(&format!("panic: {what} at {at} on thread {who}"));
        previous(info);
    }));
}

pub struct Log {
    file: Option<File>,
    tag: &'static str,
    dir: PathBuf,
}

impl Log {
    pub fn open(dir: &Path, tag: &'static str) -> Log {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(FILE))
            .ok();
        Log {
            file,
            tag,
            dir: dir.to_path_buf(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn line(&mut self, text: &str) {
        if let Some(f) = self.file.as_mut() {
            // One string, one write: see the module note.
            let _ = f.write_all(format!("{} [{}] {}\n", stamp(), self.tag, text).as_bytes());
            let _ = f.flush();
        }
    }

    /// The refusal dump, on demand. One file per dump so nothing is overwritten.
    ///
    /// `census` is [`crate::shell::gpu::rest_census`]'s text, appended verbatim: the one
    /// on-demand diagnostic file the program already writes is where the rest census is
    /// read from too, rather than a seventh tray item or a poll that would wake the very
    /// thread it measures (`spec.md` §8, ticket `look/32`).
    pub fn dump_refusals(&mut self, ring: &RefusalRing, census: &str) -> Option<PathBuf> {
        let t = unsafe { GetLocalTime() };
        let name = format!(
            "refusals-{:04}{:02}{:02}-{:02}{:02}{:02}.txt",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        );
        let path = self.dir.join(name);
        let mut f = File::create(&path).ok()?;
        let _ = writeln!(f, "# NiriWin refusal dump {}", stamp());
        let _ = writeln!(f, "# lifetime totals per reason");
        for (reason, n) in ring.histogram() {
            let _ = writeln!(f, "{n:6}  {reason}");
        }
        let _ = writeln!(f, "# last {} refusals (uptime ms, reason, window)", ring.len());
        for r in ring.iter() {
            let _ = writeln!(f, "{:>10}  {:<18} {}", r.at_ms, r.reason.as_str(), r.identity);
        }
        let _ = write!(f, "{census}");
        Some(path)
    }
}
