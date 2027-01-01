//! **What the machine is switched to by itself**: Night light and Do not disturb by the hour, the power mode
//! by what it runs on and by what runs on it. Pure: the hour, the plug and the programs in, what to switch
//! out. A switch is thrown when its rule changes its mind and at no other time, so a hand in between holds.

/// When something is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hours {
    /// By hand only.
    #[default]
    Never,
    /// From sunset to sunrise.
    Sunset,
    /// From one minute of the day to another, over midnight too.
    Between(u32, u32),
}

/// Where no weather says when the sun goes and comes.
const DARK: (u32, u32) = (20 * 60, 7 * 60);

impl Hours {
    /// `""` or `off`, `sunset`, `22:00-07:30`.
    pub fn parse(s: &str) -> Option<Hours> {
        let minute = |t: &str| {
            let (h, m) = t.trim().split_once(':')?;
            let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
            (h < 24 && m < 60).then_some(h * 60 + m)
        };
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "off" => Some(Hours::Never),
            "sunset" => Some(Hours::Sunset),
            s => {
                let (a, b) = s.split_once('-')?;
                let (a, b) = (minute(a)?, minute(b)?);
                (a != b).then_some(Hours::Between(a, b))
            }
        }
    }

    pub fn spelled(self) -> String {
        match self {
            Hours::Never => String::new(),
            Hours::Sunset => "sunset".into(),
            Hours::Between(a, b) => format!("{:02}:{:02}-{:02}:{:02}", a / 60, a % 60, b / 60, b % 60),
        }
    }

    /// Whether it is on at `minute` of the day; `sun`: when it rises and sets. `None`: no rule.
    pub fn at(self, minute: u32, sun: Option<(u32, u32)>) -> Option<bool> {
        let (a, b) = match self {
            Hours::Never => return None,
            Hours::Sunset => sun.map_or(DARK, |(rise, set)| (set, rise)),
            Hours::Between(a, b) => (a, b),
        };
        Some(if a < b { (a..b).contains(&minute) } else { minute >= a || minute < b })
    }

    /// The start (`end`: the end) moved by `by` minutes, round the clock.
    pub fn moved(self, end: bool, by: i32) -> Hours {
        let Hours::Between(a, b) = self else { return self };
        let to = |m: u32| (m as i32 + by).rem_euclid(24 * 60) as u32;
        let (a, b) = if end { (a, to(b)) } else { (to(a), b) };
        if a == b { self } else { Hours::Between(a, b) }
    }
}

/// The power modes, by their place in Windows' own slider; the first word: no rule.
pub const MODES: [&str; 4] = ["leave", "efficiency", "balanced", "performance"];

pub fn mode(word: &str) -> Option<Option<u8>> {
    MODES.iter().position(|m| m.eq_ignore_ascii_case(word.trim())).map(|i| (i as u8).checked_sub(1))
}

pub fn mode_word(m: Option<u8>) -> &'static str {
    MODES[m.map_or(0, |m| (m as usize + 1).min(3))]
}

/// **How a program is held** while it runs, said once and kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Habit {
    /// It does not ask for attention: no flash on its task, no messages from its tray icon.
    Quiet,
    /// Heard only while it is in front.
    Hush,
    /// While it is in front everyone else is quiet: Do not disturb.
    Focus,
    /// The screen stays on while it runs.
    Awake,
    /// Off the fast cores while it is not in front.
    Eco,
}

impl Habit {
    pub const ALL: [Habit; 5] = [Habit::Quiet, Habit::Hush, Habit::Focus, Habit::Awake, Habit::Eco];
    pub fn word(self) -> &'static str {
        ["quiet", "hush", "focus", "awake", "eco"][self as usize]
    }
    pub fn parse(s: &str) -> Option<Habit> {
        Habit::ALL.into_iter().find(|h| h.word().eq_ignore_ascii_case(s.trim()))
    }
}

/// `chat.exe=quiet+hush, game.exe=focus`: a word that is no habit is left out, and a program with none.
pub fn read_habits<'a>(list: impl IntoIterator<Item = &'a str>) -> Vec<(String, Vec<Habit>)> {
    let mut out: Vec<(String, Vec<Habit>)> = Vec::new();
    for (exe, words) in list.into_iter().filter_map(|e| e.rsplit_once('=')) {
        let name = name_of(exe);
        let mut h: Vec<Habit> = words.split('+').filter_map(Habit::parse).collect();
        h.sort();
        h.dedup();
        if !name.is_empty() && !h.is_empty() {
            out.retain(|(e, _)| *e != name);
            out.push((name, h));
        }
    }
    out
}

pub fn spell_habits(p: &[(String, Vec<Habit>)]) -> Vec<String> {
    p.iter().map(|(e, h)| format!("{e}={}", h.iter().map(|h| h.word()).collect::<Vec<_>>().join("+"))).collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub night: Hours,
    pub quiet: Hours,
    /// The power mode at the plug and on the battery; `None`: left as it is.
    pub plugged: Option<u8>,
    pub battery: Option<u8>,
    /// Executable names (or paths) and the mode the machine is in while one runs.
    pub programs: Vec<(String, u8)>,
    /// Executable names and how each is held.
    pub habits: Vec<(String, Vec<Habit>)>,
}

/// The file's name of a path, in lower case: what a program is known by here.
pub fn name_of(exe: &str) -> String {
    exe.rsplit(['\\', '/']).next().unwrap_or(exe).trim().to_lowercase()
}

/// `game.exe=performance, blender.exe=performance`: what is none is left out.
pub fn read_programs<'a>(list: impl IntoIterator<Item = &'a str>) -> Vec<(String, u8)> {
    list.into_iter()
        .filter_map(|e| {
            let (exe, m) = e.rsplit_once('=')?;
            Some((name_of(exe), mode(m)??)).filter(|(e, _)| !e.is_empty())
        })
        .collect()
}

impl Rules {
    pub fn any(&self) -> bool {
        *self != Rules::default()
    }

    pub fn rule_of(&self, exe: &str) -> Option<u8> {
        let name = name_of(exe);
        self.programs.iter().find(|(e, _)| *e == name).map(|(_, m)| *m)
    }

    /// The programs as the file has them, the one at `exe` set to `m`.
    pub fn with_rule(&self, exe: &str, m: Option<u8>) -> Vec<(String, u8)> {
        let name = name_of(exe);
        let mut out: Vec<(String, u8)> = self.programs.iter().filter(|(e, _)| *e != name).cloned().collect();
        out.extend(m.map(|m| (name, m)));
        out
    }

    pub fn has(&self, exe: &str, h: Habit) -> bool {
        let name = name_of(exe);
        self.habits.iter().any(|(e, l)| *e == name && l.contains(&h))
    }

    /// The habits as the file has them, `h` of the program at `exe` taken up or dropped.
    pub fn with_habit(&self, exe: &str, h: Habit, on: bool) -> Vec<(String, Vec<Habit>)> {
        let name = name_of(exe);
        let mut out = self.habits.clone();
        if !out.iter().any(|(e, _)| *e == name) {
            out.push((name.clone(), Vec::new()));
        }
        for (_, l) in out.iter_mut().filter(|(e, _)| *e == name) {
            l.retain(|x| *x != h);
            l.extend(on.then_some(h));
            l.sort();
        }
        out.retain(|(_, l)| !l.is_empty());
        out
    }

    /// The programs with habit `h` that run, and are not in front.
    pub fn behind(&self, h: Habit, f: &Facts) -> Vec<String> {
        self.habits.iter().filter(|(e, l)| l.contains(&h) && f.running.contains(e) && f.front.as_ref() != Some(e)).map(|(e, _)| e.clone()).collect()
    }

    fn wish(&self, f: &Facts) -> Wish {
        // Of two programs that disagree the one that wants more has it.
        let program = self.programs.iter().filter(|(e, _)| f.running.iter().any(|r| r == e)).map(|(_, m)| *m).max();
        Wish {
            night: self.night.at(f.minute, f.sun),
            quiet: self.quiet.at(f.minute, f.sun),
            base: match f.plugged {
                Some(true) => self.plugged,
                Some(false) => self.battery,
                None => None,
            },
            program,
            focus: f.front.as_ref().is_some_and(|e| f.running.contains(e) && self.has(e, Habit::Focus)),
            awake: f.running.iter().any(|e| self.has(e, Habit::Awake)),
        }
    }
}

/// The programs as one line, and as the entries of a list.
pub fn spell_programs(p: &[(String, u8)]) -> Vec<String> {
    p.iter().map(|(e, m)| format!("{e}={}", mode_word(Some(*m)))).collect()
}

#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// Of the day.
    pub minute: u32,
    /// The minutes the sun rises and sets.
    pub sun: Option<(u32, u32)>,
    pub plugged: Option<bool>,
    /// The programs that run, as [`name_of`] has them.
    pub running: Vec<String>,
    /// The one in front; over one of our own windows the last one stands, on the bare desktop it is nobody.
    pub front: Option<String>,
    /// Whether everyone is quiet now.
    pub quiet: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Wish {
    night: Option<bool>,
    quiet: Option<bool>,
    base: Option<u8>,
    program: Option<u8>,
    focus: bool,
    awake: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Night(bool),
    Quiet(bool),
    Power(u8),
    Awake(bool),
}

/// **What is known of the sound of one program heard only in front.** Windows remembers a mute past the
/// program's end and ours, so a session met already muted counts as a leftover of ours and is heard in front; one
/// a person mutes there while it is known stays muted, and one a person lets speak behind goes on speaking.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hushed {
    known: std::collections::HashSet<String>,
    /// Those dealt with since it went behind.
    held: std::collections::HashSet<String>,
    /// It owes a program that comes forward its voice.
    owes: bool,
}

impl Hushed {
    /// Its session `id`, as it is now: whether to mute it (`Some(true)`), to let it speak, or to leave it.
    pub fn see(&mut self, id: &str, muted: bool, behind: bool) -> Option<bool> {
        let new = self.known.insert(id.into());
        if !behind {
            return (muted && (new || self.owes)).then_some(false);
        }
        let first = self.held.insert(id.into());
        self.owes |= if muted { new } else { first };
        (!muted && first).then_some(true)
    }

    /// Every session was seen (`any`: there was one). `false`: nothing of it is owed or needs to be known.
    pub fn settle(&mut self, any: bool, behind: bool) -> bool {
        if !behind {
            self.held.clear();
            self.owes &= !any;
        }
        any || self.owes
    }
}

/// What was asked for last.
#[derive(Clone, Copy, Debug, Default)]
pub struct Runner {
    last: Wish,
    /// The mode the machine was in when a program's rule took it.
    before: Option<u8>,
    /// Whether everyone was quiet when a program in front made them so.
    loud: Option<bool>,
}

impl Runner {
    /// What to switch now; `now`: the power mode as it is.
    pub fn step(&mut self, rules: &Rules, f: &Facts, now: Option<u8>) -> Vec<Do> {
        let (was, w) = (self.last, rules.wish(f));
        self.last = w;
        let mut out = Vec::new();
        out.extend(w.night.filter(|_| w.night != was.night).map(Do::Night));
        let hours = w.quiet.filter(|_| w.quiet != was.quiet);
        match (was.focus, w.focus) {
            (false, true) => {
                self.loud = hours.or(f.quiet);
                out.extend((self.loud != Some(true)).then_some(Do::Quiet(true)));
            }
            // It is in front no more: as it was, or as the hour has it by now.
            (true, false) => {
                let to = hours.or(self.loud.take()).unwrap_or(false);
                out.extend((!to).then_some(Do::Quiet(false)));
            }
            // The hour's word waits until it is not in front.
            (true, true) => self.loud = hours.or(self.loud),
            (false, false) => out.extend(hours.map(Do::Quiet)),
        }
        out.extend((w.awake != was.awake).then_some(Do::Awake(w.awake)));
        let power = match (was.program, w.program) {
            (None, Some(m)) => {
                self.before = now;
                Some(m)
            }
            (Some(a), Some(b)) => (a != b).then_some(b),
            // The program is gone: what the plug says, or what there was.
            (Some(_), None) => w.base.or(self.before.take()),
            (None, None) => w.base.filter(|_| w.base != was.base),
        };
        out.extend(power.filter(|m| Some(*m) != now).map(Do::Power));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(h: u32, m: u32) -> Facts {
        Facts { minute: h * 60 + m, plugged: Some(true), ..Default::default() }
    }

    #[test]
    fn hours_are_read_written_and_run_over_midnight() {
        let h = Hours::parse(" 22:00 - 07:30 ").unwrap();
        assert_eq!((h, h.spelled().as_str()), (Hours::Between(1320, 450), "22:00-07:30"));
        assert_eq!([21 * 60, 1320, 0, 449, 450].map(|m| h.at(m, None)), [Some(false), Some(true), Some(true), Some(true), Some(false)]);
        assert_eq!(Hours::parse("12:00-13:00").unwrap().at(750, None), Some(true));
        for bad in ["25:00-07:00", "22-7", "07:00-07:00", "dusk"] {
            assert_eq!(Hours::parse(bad), None, "{bad}");
        }
        assert_eq!((Hours::parse("off"), Hours::Never.at(5, None)), (Some(Hours::Never), None));
        assert_eq!(h.moved(true, 45), Hours::Between(1320, 495));
        assert_eq!(h.moved(false, 150), Hours::Between(30, 450), "past midnight");
        assert_eq!(Hours::Between(60, 90).moved(false, 30), Hours::Between(60, 90), "never empty");
    }

    #[test]
    fn sunset_goes_by_the_sun_and_by_the_clock_without_one() {
        let sun = Some((8 * 60, 18 * 60));
        assert_eq!((Hours::Sunset.at(1110, sun), Hours::Sunset.at(1110, None)), (Some(true), Some(false)));
        assert_eq!(Hours::Sunset.at(470, sun), Some(true));
    }

    #[test]
    fn a_switch_is_thrown_once_and_a_hand_in_between_holds() {
        let rules = Rules { night: Hours::Between(1200, 420), quiet: Hours::Between(1380, 480), ..Default::default() };
        let mut r = Runner::default();
        assert_eq!(r.step(&rules, &at(19, 59), None), [Do::Night(false), Do::Quiet(false)]);
        assert_eq!(r.step(&rules, &at(20, 0), None), [Do::Night(true)]);
        assert_eq!(r.step(&rules, &at(21, 0), None), [], "nothing new: whatever a hand did stands");
        assert_eq!(r.step(&rules, &at(23, 0), None), [Do::Quiet(true)]);
        assert_eq!(r.step(&rules, &at(7, 0), None), [Do::Night(false)]);
    }

    #[test]
    fn a_program_takes_the_power_mode_and_gives_it_back() {
        let rules = Rules { programs: read_programs(["C:\\Games\\Game.exe=performance", "x.exe=fast", "calm.exe=efficiency"]), ..Default::default() };
        assert_eq!(rules.programs, [("game.exe".to_string(), 2), ("calm.exe".into(), 0)]);
        let mut r = Runner::default();
        let run = |p: &[&str]| Facts { running: p.iter().map(|s| s.to_string()).collect(), ..at(12, 0) };
        assert_eq!(r.step(&rules, &run(&[]), Some(1)), []);
        assert_eq!(r.step(&rules, &run(&["game.exe", "calm.exe"]), Some(1)), [Do::Power(2)], "the one that wants more");
        assert_eq!(r.step(&rules, &run(&["calm.exe"]), Some(2)), [Do::Power(0)]);
        assert_eq!(r.step(&rules, &run(&[]), Some(0)), [Do::Power(1)], "as it was before them");
        assert_eq!(r.step(&rules, &run(&[]), Some(1)), []);
    }

    #[test]
    fn the_plug_has_its_mode_and_the_battery_another() {
        let rules = Rules { plugged: Some(2), battery: Some(0), programs: vec![("game.exe".into(), 2)], ..Default::default() };
        let mut r = Runner::default();
        let on = |plugged, p: &[&str]| Facts { plugged: Some(plugged), running: p.iter().map(|s| s.to_string()).collect(), ..at(12, 0) };
        assert_eq!(r.step(&rules, &on(true, &[]), Some(1)), [Do::Power(2)]);
        assert_eq!(r.step(&rules, &on(false, &[]), Some(2)), [Do::Power(0)]);
        assert_eq!(r.step(&rules, &on(false, &["game.exe"]), Some(0)), [Do::Power(2)]);
        assert_eq!(r.step(&rules, &on(false, &[]), Some(2)), [Do::Power(0)], "back to the battery's");
    }

    #[test]
    fn habits_are_read_written_taken_up_and_dropped() {
        let r = Rules { habits: read_habits(["C:\\x\\Chat.exe=hush+quiet+loud", "none.exe=", "game.exe=focus"]), ..Default::default() };
        assert_eq!(spell_habits(&r.habits), ["chat.exe=quiet+hush", "game.exe=focus"]);
        assert!(r.has("D:/CHAT.EXE", Habit::Hush) && !r.has("chat.exe", Habit::Eco));
        assert_eq!(spell_habits(&r.with_habit("chat.exe", Habit::Quiet, false)), ["chat.exe=hush", "game.exe=focus"]);
        assert_eq!(spell_habits(&r.with_habit("game.exe", Habit::Focus, false)), ["chat.exe=quiet+hush"]);
        assert_eq!(spell_habits(&r.with_habit("new.exe", Habit::Eco, true)).last().unwrap(), "new.exe=eco");
    }

    #[test]
    fn a_program_in_front_quiets_the_rest_and_gives_it_back() {
        let rules = Rules { quiet: Hours::Between(1380, 480), habits: read_habits(["game.exe=focus"]), ..Default::default() };
        let mut r = Runner::default();
        let on = |h, front: &str, quiet| Facts { front: Some(front.into()), running: vec!["game.exe".into()], quiet: Some(quiet), ..at(h, 0) };
        assert_eq!(r.step(&rules, &on(12, "a.exe", false), None), [Do::Quiet(false)]);
        assert_eq!(r.step(&rules, &on(12, "game.exe", false), None), [Do::Quiet(true)]);
        assert_eq!(r.step(&rules, &on(13, "game.exe", true), None), []);
        assert_eq!(r.step(&rules, &on(13, "a.exe", true), None), [Do::Quiet(false)]);
        // Quiet by hand before it: quiet after it.
        assert_eq!(r.step(&rules, &on(14, "game.exe", true), None), []);
        assert_eq!(r.step(&rules, &on(14, "a.exe", true), None), []);
        // The quiet hours began while it was in front: they stand.
        assert_eq!(r.step(&rules, &on(22, "game.exe", false), None), [Do::Quiet(true)]);
        assert_eq!(r.step(&rules, &on(23, "game.exe", true), None), []);
        assert_eq!(r.step(&rules, &on(23, "a.exe", true), None), []);
        assert_eq!(r.step(&rules, &on(9, "a.exe", true), None), [Do::Quiet(false)]);
        // Its last window went and nobody came forward; and the rule itself taken away while it is in front.
        assert_eq!(r.step(&rules, &on(9, "game.exe", false), None), [Do::Quiet(true)]);
        assert_eq!(r.step(&rules, &on(9, "", true), None), [Do::Quiet(false)]);
        assert_eq!(r.step(&rules, &on(9, "game.exe", false), None), [Do::Quiet(true)]);
        assert_eq!(r.step(&Rules::default(), &Facts::default(), None), [Do::Quiet(false)]);
    }

    #[test]
    fn a_program_heard_only_in_front_always_gets_its_voice_back() {
        let mut h = Hushed::default();
        assert_eq!((h.see("a", false, true), h.settle(true, true)), (Some(true), true), "muted as it goes behind");
        assert_eq!(h.see("a", true, true), None);
        assert_eq!(h.see("a", false, true), None, "a hand let it speak there: so be it");
        assert_eq!(h.see("b", true, true), None, "one born muted: Windows remembers ours");
        assert_eq!((h.see("a", false, false), h.see("b", true, false), h.settle(true, false)), (None, Some(false), true));
        // Muted by a person while it is in front, it stays so.
        assert_eq!((h.see("a", true, false), h.settle(true, false)), (None, true));
        assert_eq!((h.see("a", true, true), h.settle(true, true), h.see("a", true, false)), (None, true, None));
        // It quits behind and comes back in front.
        let mut h = Hushed::default();
        h.see("a", false, true);
        assert!(h.settle(false, true) && h.settle(false, false), "owed until it is there to be given");
        assert_eq!((h.see("c", true, false), h.settle(true, false), h.settle(false, false)), (Some(false), true, false));
        // NiriWin was killed with it muted.
        assert_eq!(Hushed::default().see("a", true, false), Some(false));
    }

    #[test]
    fn the_screen_stays_on_while_one_runs_and_only_those_behind_are_held() {
        let rules = Rules { habits: read_habits(["film.exe=awake", "chat.exe=hush+eco"]), ..Default::default() };
        let mut r = Runner::default();
        let f = |run: &[&str], front: &str| Facts { running: run.iter().map(|s| s.to_string()).collect(), front: Some(front.into()), ..at(12, 0) };
        assert_eq!(r.step(&rules, &f(&["film.exe"], "a.exe"), None), [Do::Awake(true)]);
        assert_eq!(r.step(&rules, &f(&[], "a.exe"), None), [Do::Awake(false)]);
        assert_eq!(rules.behind(Habit::Hush, &f(&["chat.exe"], "a.exe")), ["chat.exe"]);
        assert!(rules.behind(Habit::Hush, &f(&["chat.exe"], "chat.exe")).is_empty() && rules.behind(Habit::Eco, &f(&[], "a.exe")).is_empty());
    }

    #[test]
    fn a_rule_is_set_changed_and_taken_away() {
        let r = Rules { programs: vec![("a.exe".into(), 1)], ..Default::default() };
        assert_eq!(r.with_rule("C:\\x\\B.exe", Some(2)), [("a.exe".to_string(), 1), ("b.exe".into(), 2)]);
        assert_eq!(r.with_rule("A.EXE", None), []);
        assert_eq!((r.rule_of("D:/A.exe"), r.rule_of("b.exe")), (Some(1), None));
        assert_eq!(spell_programs(&r.programs), ["a.exe=balanced"]);
        assert_eq!((mode("Performance"), mode("leave"), mode("fast")), (Some(Some(2)), Some(None), None));
    }
}
