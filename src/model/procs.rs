//! **What the machine is busy with**: two readings of its processes in, the programs that take the most out,
//! a program with its helpers counted as one. Pure.

/// One process as it was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub pid: u32,
    pub name: String,
    /// Processor time spent since it started, 100 ns.
    pub busy: u64,
    /// Bytes in memory.
    pub memory: u64,
}

/// A program and what it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub name: String,
    pub pids: Vec<u32>,
    /// Percent of the whole processor.
    pub cpu: f32,
    pub memory: u64,
}

/// A program's name by its path, as it is shown: `C:\x\player.exe` is Player.
pub fn titled(exe: &str) -> String {
    let file = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    let mut c = stem.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// Whole percents and whole megabytes are what is shown: a change under them is none.
fn shown(p: &Proc) -> (u32, u64) {
    (p.cpu.round() as u32, p.memory >> 20)
}

/// **The `n` busiest programs of `now`**, `before` having been read `span` 100 ns earlier on `cores` cores:
/// by the processor, then by memory.
pub fn busiest(before: &[Sample], now: &[Sample], span: u64, cores: u32, n: usize) -> Vec<Proc> {
    let whole = (span.max(1) * u64::from(cores.max(1))) as f32;
    let mut out: Vec<Proc> = Vec::new();
    for s in now {
        // A new process with an old number has spent less than the old one had.
        let spent = before.iter().find(|b| b.pid == s.pid && b.name == s.name).map_or(0, |b| s.busy.saturating_sub(b.busy));
        let cpu = spent as f32 / whole * 100.0;
        match out.iter_mut().find(|p| p.name.eq_ignore_ascii_case(&s.name)) {
            Some(p) => {
                p.pids.push(s.pid);
                p.cpu += cpu;
                p.memory += s.memory;
            }
            None => out.push(Proc { name: s.name.clone(), pids: vec![s.pid], cpu, memory: s.memory }),
        }
    }
    out.sort_by(|a, b| shown(b).cmp(&shown(a)).then(a.name.cmp(&b.name)));
    out.truncate(n);
    out
}

/// Programs the session does not live without (the frame of every Store app's window is one process): shown,
/// never ended from here.
pub fn vital(name: &str) -> bool {
    const VITAL: [&str; 12] = ["applicationframehost.exe", "csrss.exe", "winlogon.exe", "wininit.exe", "dwm.exe", "smss.exe", "lsass.exe", "services.exe", "svchost.exe", "explorer.exe", "sihost.exe", "niriwin.exe"];
    VITAL.iter().any(|v| v.eq_ignore_ascii_case(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(pid: u32, name: &str, busy: u64, mb: u64) -> Sample {
        Sample { pid, name: name.into(), busy, memory: mb << 20 }
    }

    #[test]
    fn a_program_and_its_helpers_are_one_and_the_busiest_is_first() {
        let before = [s(1, "web.exe", 0, 100), s(2, "Web.exe", 500, 100), s(3, "calm.exe", 0, 900), s(4, "old.exe", 9_000, 1)];
        let now = [s(1, "web.exe", 1_000, 100), s(2, "Web.exe", 1_500, 100), s(3, "calm.exe", 0, 900), s(4, "new.exe", 100, 1)];
        let top = busiest(&before, &now, 1_000, 4, 3);
        assert_eq!(top.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["web.exe", "calm.exe", "new.exe"]);
        assert_eq!((top[0].cpu, top[0].memory >> 20, top[0].pids.clone()), (50.0, 200, vec![1, 2]));
        assert_eq!(top[2].cpu, 0.0, "another program under an old number starts from nothing");
    }

    #[test]
    fn what_the_session_stands_on_is_not_ended_from_here() {
        assert!(vital("DWM.exe") && vital("NiriWin.exe") && !vital("notepad.exe"));
    }
}
