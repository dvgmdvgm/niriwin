//! **A context menu, as data** (ADR 0026): what its rows are, where each stands, what a key or a press on it
//! does. Pure, and the only description of a menu there is: `crate::shell::menu` has the one window and
//! the one painter for all of them, in the skin that is on. A new menu is a [`Menu`] of its own choices.

use crate::model::frame::Box2;
use crate::model::shell_config::Side;

/// What stands before a menu's title.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Face {
    #[default]
    None,
    Icon(&'static str),
    /// A program's own icon, by its path.
    Program(String),
}

/// What a row says of itself at its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    None,
    /// A switch: it is pressed and the menu stays.
    Switch(bool),
    /// One of several, or a mark a program put there.
    Tick(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell<A> {
    /// An icon's name; empty: `text` is written.
    pub icon: &'static str,
    pub text: String,
    /// Said beside the row's own name while the cell is pointed at or chosen.
    pub name: String,
    pub chosen: bool,
    pub enabled: bool,
    pub act: A,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row<A> {
    Act { icon: &'static str, label: String, note: String, state: State, enabled: bool, alarm: bool, stay: bool, act: A },
    /// A slider, 0 to 100; its icon is a button of its own when there is a `mute`.
    Level { icon: &'static str, label: String, value: u32, muted: bool, mute: Option<A>, act: A },
    /// One of a few, all in sight.
    Pick { icon: &'static str, label: String, stay: bool, cells: Vec<Cell<A>> },
    /// Another page of the same menu.
    More { icon: &'static str, label: String, note: String, menu: Menu<A> },
    Rule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu<A> {
    pub face: Face,
    pub title: String,
    pub note: String,
    pub rows: Vec<Row<A>>,
}

impl<A> Default for Menu<A> {
    fn default() -> Self {
        Menu { face: Face::None, title: String::new(), note: String::new(), rows: Vec::new() }
    }
}

impl<A> Menu<A> {
    pub fn new(face: Face, title: impl Into<String>, note: impl Into<String>) -> Menu<A> {
        Menu { face, title: title.into(), note: note.into(), rows: Vec::new() }
    }

    pub fn row(mut self, r: Row<A>) -> Self {
        self.rows.push(r);
        self
    }

    /// A plain row: pressed, it is done and the menu goes.
    pub fn act(self, icon: &'static str, label: impl Into<String>, act: A) -> Self {
        self.row(Row::Act { icon, label: label.into(), note: String::new(), state: State::None, enabled: true, alarm: false, stay: false, act })
    }

    /// The same of what cannot be taken back.
    pub fn alarm(self, icon: &'static str, label: impl Into<String>, act: A) -> Self {
        self.row(Row::Act { icon, label: label.into(), note: String::new(), state: State::None, enabled: true, alarm: true, stay: false, act })
    }

    pub fn switch(self, icon: &'static str, label: impl Into<String>, on: bool, act: A) -> Self {
        self.row(Row::Act { icon, label: label.into(), note: String::new(), state: State::Switch(on), enabled: true, alarm: false, stay: true, act })
    }

    /// One of several; the menu stays, so another can be tried.
    pub fn tick(self, icon: &'static str, label: impl Into<String>, on: bool, act: A) -> Self {
        self.row(Row::Act { icon, label: label.into(), note: String::new(), state: State::Tick(on), enabled: true, alarm: false, stay: true, act })
    }

    pub fn level(self, icon: &'static str, label: impl Into<String>, value: u32, mute: Option<(bool, A)>, act: A) -> Self {
        let (muted, mute) = mute.map_or((false, None), |(m, a)| (m, Some(a)));
        self.row(Row::Level { icon, label: label.into(), value: value.min(100), muted, mute, act })
    }

    /// Another page; one with nothing on it is not offered.
    pub fn more(self, icon: &'static str, label: impl Into<String>, note: impl Into<String>, menu: Menu<A>) -> Self {
        if menu.rows.is_empty() { self } else { self.row(Row::More { icon, label: label.into(), note: note.into(), menu }) }
    }

    /// A line between what is above and what comes below; none at the top, and never two.
    pub fn rule(self) -> Self {
        if matches!(self.rows.last(), None | Some(Row::Rule)) { self } else { self.row(Row::Rule) }
    }

    /// The same menu with other choices in it.
    pub fn map<B>(self, f: &mut impl FnMut(A) -> B) -> Menu<B> {
        let rows = self
            .rows
            .into_iter()
            .map(|r| match r {
                Row::Act { icon, label, note, state, enabled, alarm, stay, act } => Row::Act { icon, label, note, state, enabled, alarm, stay, act: f(act) },
                Row::Level { icon, label, value, muted, mute, act } => Row::Level { icon, label, value, muted, mute: mute.map(&mut *f), act: f(act) },
                Row::Pick { icon, label, stay, cells } => {
                    let cells = cells.into_iter().map(|c| Cell { icon: c.icon, text: c.text, name: c.name, chosen: c.chosen, enabled: c.enabled, act: f(c.act) }).collect();
                    Row::Pick { icon, label, stay, cells }
                }
                Row::More { icon, label, note, menu } => Row::More { icon, label, note, menu: menu.map(f) },
                Row::Rule => Row::Rule,
            })
            .collect();
        Menu { face: self.face, title: self.title, note: self.note, rows }
    }

    /// What was just pressed shown as done, before those who do it have said so: a switch thrown, one of several
    /// chosen, a slider where the hand has it.
    pub fn answer(&mut self, trail: &[usize], s: Spot, value: Option<u32>) {
        if let Some((i, rest)) = trail.split_first() {
            if let Some(Row::More { menu, .. }) = self.rows.get_mut(*i) {
                menu.answer(rest, s, value);
            }
            return;
        }
        if let Some(Row::Act { state: State::Tick(_), .. }) = s.row().and_then(|i| self.rows.get(i)) {
            for (n, r) in self.rows.iter_mut().enumerate() {
                if let Row::Act { state: State::Tick(on), .. } = r {
                    *on = s == Spot::Row(n);
                }
            }
        }
        match (s, s.row().and_then(|i| self.rows.get_mut(i))) {
            (Spot::Row(_), Some(Row::Act { state: State::Switch(on), .. })) => *on = !*on,
            (_, Some(Row::Level { value: v, .. })) if value.is_some() => *v = value.unwrap_or(*v),
            (_, Some(Row::Level { muted, .. })) => *muted = !*muted,
            (Spot::Cell(_, n), Some(Row::Pick { cells, .. })) => cells.iter_mut().enumerate().for_each(|(i, c)| c.chosen = i == n),
            _ => {}
        }
    }

    /// The row here that is row `i` of `was`: of its kind and by its words.
    fn like(&self, was: &Menu<A>, i: usize) -> Option<usize> {
        let word = |r: &Row<A>| match r {
            Row::Act { label, .. } => (0, label.clone()),
            Row::Level { label, .. } => (1, label.clone()),
            Row::Pick { label, .. } => (2, label.clone()),
            Row::More { label, .. } => (3, label.clone()),
            Row::Rule => (4, String::new()),
        };
        let w = word(was.rows.get(i)?);
        let nth = was.rows[..i].iter().filter(|r| word(r) == w).count();
        self.rows.iter().enumerate().filter(|(_, r)| word(r) == w).nth(nth).map(|(n, _)| n)
    }

    /// What the switch or the mute at `s` says now, 1 or 0; `None`: it is neither.
    pub fn thrown(&self, trail: &[usize], s: Spot) -> Option<u32> {
        match (s, s.row().and_then(|i| self.page(trail).0.rows.get(i))) {
            (Spot::Row(_), Some(Row::Act { state: State::Switch(on), .. })) => Some(*on as u32),
            (Spot::Mute(_), Some(Row::Level { muted, .. })) => Some(*muted as u32),
            _ => None,
        }
    }

    /// The page behind the rows `trail` names, and how many of them there still are.
    pub fn page(&self, trail: &[usize]) -> (&Menu<A>, usize) {
        let mut at = self;
        for (n, i) in trail.iter().enumerate() {
            match at.rows.get(*i) {
                Some(Row::More { menu, .. }) => at = menu,
                _ => return (at, n),
            }
        }
        (at, trail.len())
    }

    /// Every page's size, this one's first (`deep`: it was come to from another).
    pub fn sizes(&self, deep: bool) -> Vec<(f32, f32)> {
        let p = plan(self, deep);
        let mut out = vec![(p.w, p.h)];
        for r in &self.rows {
            if let Row::More { menu, .. } = r {
                out.extend(menu.sizes(true));
            }
        }
        out
    }
}

// ------------------------------------------------------------------------------ where things stand

/// All in logical px.
pub const PAD: f32 = 8.0;
const HEAD: f32 = 46.0;
const BACK: f32 = 34.0;
const ROW: f32 = 32.0;
const LEVEL: f32 = 36.0;
const PICK: f32 = 56.0;
const RULE: f32 = 9.0;
/// How narrow and how wide a menu is: what is longer is cut with an ellipsis.
const WIDE: (f32, f32) = (252.0, 360.0);

/// What answers the pointer: a page back, a row, a slider's own button, a cell of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Back,
    Row(usize),
    Mute(usize),
    Cell(usize, usize),
}

impl Spot {
    fn row(self) -> Option<usize> {
        match self {
            Spot::Back => None,
            Spot::Row(i) | Spot::Mute(i) | Spot::Cell(i, _) => Some(i),
        }
    }
}

/// A page laid out: logical px from its corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub w: f32,
    pub h: f32,
    pub head: Option<Box2>,
    /// Each row's box, in order.
    pub rows: Vec<Box2>,
    /// What answers, the later over the earlier.
    pub spots: Vec<(Box2, Spot)>,
}

/// A slider's track in its row.
pub fn track(b: &Box2) -> Box2 {
    Box2::new(b.l + 38.0, b.t, b.r - 42.0, b.b)
}

pub fn plan<A>(m: &Menu<A>, deep: bool) -> Plan {
    // The widest face's letter, about; the painter cuts what turns out longer.
    let long = m.rows.iter().map(|r| match r {
        Row::Act { label, note, state, .. } => label.chars().count() + note.chars().count() + if *state == State::None { 0 } else { 5 },
        Row::More { label, note, .. } => label.chars().count() + note.chars().count() + 3,
        Row::Pick { label, cells, .. } => {
            let named = cells.iter().map(|c| c.name.chars().count()).max().unwrap_or(0);
            (label.chars().count() + named).max(cells.iter().map(|c| c.text.chars().count() + 2).sum())
        }
        _ => 0,
    });
    let w = (long.max().unwrap_or(0) as f32 * 7.6 + 62.0).clamp(WIDE.0, WIDE.1);
    let mut p = Plan { w, h: PAD, head: None, rows: Vec::new(), spots: Vec::new() };
    let next = |h: f32, p: &mut Plan| {
        let b = Box2::new(PAD, p.h, w - PAD, p.h + h);
        p.h += h;
        b
    };
    if deep || !m.title.is_empty() {
        let b = next(if deep { BACK } else { HEAD }, &mut p);
        p.head = Some(b);
        if deep {
            p.spots.push((b, Spot::Back));
        }
    }
    for (i, r) in m.rows.iter().enumerate() {
        let b = next(
            match r {
                Row::Act { .. } | Row::More { .. } => ROW,
                Row::Level { .. } => LEVEL,
                Row::Pick { .. } => PICK,
                Row::Rule => RULE,
            },
            &mut p,
        );
        p.rows.push(b);
        match r {
            Row::Act { enabled: false, .. } | Row::Rule => {}
            Row::Act { .. } | Row::More { .. } => p.spots.push((b, Spot::Row(i))),
            Row::Level { mute, .. } => {
                p.spots.push((b, Spot::Row(i)));
                if mute.is_some() {
                    p.spots.push((Box2::new(b.l, b.t, b.l + 34.0, b.b), Spot::Mute(i)));
                }
            }
            Row::Pick { cells, .. } => {
                let one = (b.w() - 8.0) / cells.len().max(1) as f32;
                for (n, _) in cells.iter().enumerate().filter(|(_, c)| c.enabled) {
                    p.spots.push((cell(&b, one, n), Spot::Cell(i, n)));
                }
            }
        }
    }
    p.h += PAD;
    p
}

fn cell(b: &Box2, one: f32, n: usize) -> Box2 {
    Box2::new(b.l + 4.0 + one * n as f32, b.t + 24.0, b.l + 4.0 + one * (n + 1) as f32, b.b - 4.0)
}

/// Cell `n` of `of` in a row of cells whose box is `b`.
pub fn cell_of(b: &Box2, of: usize, n: usize) -> Box2 {
    cell(b, (b.w() - 8.0) / of.max(1) as f32, n)
}

impl Plan {
    pub fn at(&self, x: f32, y: f32) -> Option<Spot> {
        self.spots.iter().rev().find(|(b, _)| b.contains(x, y)).map(|(_, s)| *s)
    }

    pub fn of(&self, s: Spot) -> Option<Box2> {
        self.spots.iter().find(|(_, x)| *x == s).map(|(b, _)| *b)
    }
}

/// **Where a page `size` large stands** and the point it grows from: off the band it was asked on (`clear`),
/// over the pointer; elsewhere with its corner at the pointer, on the side there is room. Never off `screen`;
/// one that is higher than the screen is cut to it, and turns under the wheel.
pub fn place(size: (f32, f32), at: (f32, f32), clear: Option<(Side, Box2)>, screen: &Box2, gap: f32) -> (Box2, (f32, f32)) {
    let (w, h) = (size.0.min(screen.w() - 2.0 * gap), size.1.min(screen.h() - 2.0 * gap));
    let (x, y) = match clear {
        Some((Side::Top, b)) => (at.0 - w / 2.0, b.b + gap),
        Some((Side::Bottom, b)) => (at.0 - w / 2.0, b.t - gap - h),
        Some((Side::Left, b)) => (b.r + gap, at.1 - h / 2.0),
        Some((Side::Right, b)) => (b.l - gap - w, at.1 - h / 2.0),
        None => (
            if at.0 + w + gap > screen.r { at.0 - w } else { at.0 },
            if at.1 + h + gap > screen.b { at.1 - h } else { at.1 },
        ),
    };
    // Not `clamp`: rounding puts the far limit a hair before the near one when a page fills the screen.
    let x = x.min(screen.r - gap - w).max(screen.l + gap);
    let y = y.min(screen.b - gap - h).max(screen.t + gap);
    let b = Box2::new(x, y, x + w, y + h);
    (b, (at.0.clamp(b.l, b.r), at.1.clamp(b.t, b.b)))
}

// ------------------------------------------------------------------------------ what a hand does

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Enter,
    Escape,
    Letter(char),
}

/// What came of a key or a press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Deed<A> {
    Nothing,
    /// The menu goes.
    Close,
    /// `value`: what a slider was moved to, or a switch thrown to (1 or 0). `stay`: the menu does.
    Run { act: A, value: Option<u32>, stay: bool },
}

/// How far one press of an arrow or one notch of the wheel moves a slider.
pub const STEP: i32 = 5;

/// Which page is open, what is pointed at, and how far down a long page is turned (logical px).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Open {
    pub trail: Vec<usize>,
    pub at: Option<Spot>,
    pub scroll: f32,
}

impl Open {
    /// The menu was made anew of `was`: rows are known by their words, so one that came in above moves nothing
    /// under the hand; what is no longer there is let go of.
    pub fn settle<A>(&mut self, was: &Menu<A>, m: &Menu<A>) {
        let (mut old, mut page, mut trail) = (was, m, Vec::new());
        for i in &self.trail {
            let Some(to) = page.like(old, *i) else { break };
            let (Some(Row::More { menu: a, .. }), Some(Row::More { menu: b, .. })) = (old.rows.get(*i), page.rows.get(to)) else { break };
            trail.push(to);
            (old, page) = (a, b);
        }
        let whole = trail.len() == self.trail.len();
        self.at = self.at.filter(|_| whole).and_then(|s| {
            Some(match s {
                Spot::Back => s,
                Spot::Row(i) => Spot::Row(page.like(old, i)?),
                Spot::Mute(i) => Spot::Mute(page.like(old, i)?),
                Spot::Cell(i, n) => Spot::Cell(page.like(old, i)?, n),
            })
        });
        let p = plan(page, !trail.is_empty());
        self.trail = trail;
        self.at = self.at.filter(|s| p.of(*s).is_some());
    }

    fn turn(&mut self, trail: Vec<usize>, at: Option<Spot>) {
        *self = Open { trail, at, scroll: 0.0 };
    }

    fn back(&mut self) {
        let mut t = std::mem::take(&mut self.trail);
        let from = t.pop();
        self.turn(t, from.map(Spot::Row));
    }

    /// What pressing `s` does; `by_hand`: a page opened by a key has its first row pointed at.
    fn press_spot<A: Clone>(&mut self, m: &Menu<A>, s: Spot, by_key: bool) -> Deed<A> {
        let page = m.page(&self.trail).0;
        match (s, s.row().and_then(|i| page.rows.get(i))) {
            (Spot::Back, _) => self.back(),
            (Spot::Row(i), Some(Row::More { menu, .. })) => {
                let first = plan(menu, true).spots.iter().map(|x| x.1).find(|s| *s != Spot::Back).filter(|_| by_key);
                let mut t = self.trail.clone();
                t.push(i);
                self.turn(t, first);
            }
            (Spot::Row(_), Some(Row::Act { act, stay, enabled: true, .. })) => return Deed::Run { act: act.clone(), value: None, stay: *stay },
            (Spot::Mute(_), Some(Row::Level { mute: Some(a), .. })) => return Deed::Run { act: a.clone(), value: None, stay: true },
            // Enter on a slider is its button.
            (Spot::Row(_), Some(Row::Level { mute: Some(a), .. })) if by_key => return Deed::Run { act: a.clone(), value: None, stay: true },
            (Spot::Cell(_, n), Some(Row::Pick { cells, stay, .. })) => {
                if let Some(c) = cells.get(n).filter(|c| c.enabled) {
                    return Deed::Run { act: c.act.clone(), value: None, stay: *stay };
                }
            }
            _ => {}
        }
        Deed::Nothing
    }

    /// A press at a point of the page.
    pub fn press<A: Clone>(&mut self, m: &Menu<A>, x: f32, y: f32) -> Deed<A> {
        let (page, n) = m.page(&self.trail);
        match plan(page, n > 0).at(x, y + self.scroll) {
            Some(s) => self.press_spot(m, s, false),
            None => Deed::Nothing,
        }
    }

    /// The slider at row `i` moved to `x` of the page, or by `by`.
    pub fn slide<A: Clone>(&self, m: &Menu<A>, i: usize, to: Result<f32, i32>) -> Deed<A> {
        let (page, n) = m.page(&self.trail);
        let (Some(Row::Level { act, value, .. }), Some(b)) = (page.rows.get(i), plan(page, n > 0).rows.get(i).copied()) else { return Deed::Nothing };
        let t = track(&b);
        let v = match to {
            Ok(x) => ((x - t.l) / t.w() * 100.0).round() as i32,
            Err(by) => *value as i32 + by,
        };
        Deed::Run { act: act.clone(), value: Some(v.clamp(0, 100) as u32), stay: true }
    }

    /// The slider under a point of the page.
    pub fn level_at<A>(&self, m: &Menu<A>, x: f32, y: f32) -> Option<usize> {
        let (page, n) = m.page(&self.trail);
        match plan(page, n > 0).at(x, y + self.scroll) {
            Some(Spot::Row(i)) => matches!(page.rows.get(i), Some(Row::Level { .. })).then_some(i),
            _ => None,
        }
    }

    pub fn key<A: Clone>(&mut self, m: &Menu<A>, k: Key) -> Deed<A> {
        let (page, n) = m.page(&self.trail);
        let p = plan(page, n > 0);
        // One stop to a row: a row of cells is entered at the chosen one, a slider's button is its Enter.
        let mut stops: Vec<Spot> = Vec::new();
        for (_, s) in &p.spots {
            let known = |s: Spot| stops.iter().any(|x| x.row() == s.row());
            match *s {
                Spot::Mute(_) => {}
                s if known(s) => {}
                Spot::Cell(i, first) => {
                    let Some(Row::Pick { cells, .. }) = page.rows.get(i) else { continue };
                    stops.push(Spot::Cell(i, cells.iter().position(|c| c.chosen && c.enabled).unwrap_or(first)));
                }
                s => stops.push(s),
            }
        }
        let here = self.at.and_then(|s| stops.iter().position(|x| x.row() == s.row()));
        let len = stops.len();
        let level = self.at.and_then(Spot::row).filter(|i| matches!(page.rows.get(*i), Some(Row::Level { .. })));
        match k {
            Key::Escape if n > 0 => self.back(),
            Key::Escape => return Deed::Close,
            _ if len == 0 => {}
            Key::Down => self.at = Some(stops[here.map_or(0, |i| (i + 1) % len)]),
            Key::Up => self.at = Some(stops[here.map_or(len - 1, |i| (i + len - 1) % len)]),
            Key::Home => self.at = Some(stops[0]),
            Key::End => self.at = Some(stops[len - 1]),
            Key::Left | Key::Right => {
                let on = if k == Key::Right { 1i32 } else { -1 };
                match (self.at, level) {
                    (_, Some(i)) => return self.slide(m, i, Err(on * STEP)),
                    (Some(Spot::Cell(i, c)), _) => {
                        let cells: Vec<usize> = p.spots.iter().filter_map(|(_, s)| if let Spot::Cell(x, c) = s { (*x == i).then_some(*c) } else { None }).collect();
                        let at = cells.iter().position(|x| *x == c).unwrap_or(0) as i32;
                        self.at = Some(Spot::Cell(i, cells[(at + on).clamp(0, cells.len() as i32 - 1) as usize]));
                    }
                    (Some(Spot::Row(i)), _) if on > 0 && matches!(page.rows.get(i), Some(Row::More { .. })) => return self.press_spot(m, Spot::Row(i), true),
                    _ if on < 0 && n > 0 => self.back(),
                    _ => {}
                }
            }
            Key::Enter => {
                if let Some(s) = self.at {
                    return self.press_spot(m, s, true);
                }
            }
            Key::Letter(c) => {
                let c: String = c.to_lowercase().collect();
                let from = here.map_or(0, |i| i + 1);
                let hit = (0..len).map(|i| stops[(from + i) % len]).find(|s| {
                    let label = match s.row().and_then(|i| page.rows.get(i)) {
                        Some(Row::Act { label, .. } | Row::More { label, .. } | Row::Level { label, .. } | Row::Pick { label, .. }) => label.to_lowercase(),
                        _ => return false,
                    };
                    label.starts_with(&c)
                });
                self.at = hit.or(self.at);
            }
        }
        Deed::Nothing
    }

    /// The page turned by `by`, or so that what is pointed at is in sight; `room`: how much of it shows.
    pub fn turn_page<A>(&mut self, m: &Menu<A>, by: Option<f32>, room: f32) {
        let (page, n) = m.page(&self.trail);
        let p = plan(page, n > 0);
        let to = match (by, self.at.and_then(|s| p.of(s))) {
            (Some(by), _) => self.scroll + by,
            (None, Some(b)) => self.scroll.min(b.t - PAD).max(b.b + PAD - room),
            _ => self.scroll,
        };
        self.scroll = to.clamp(0.0, (p.h - room).max(0.0));
    }

    /// What is pointed at, in words: what a screen reader is told.
    pub fn said<A>(&self, m: &Menu<A>) -> String {
        let page = m.page(&self.trail).0;
        let on = |b: bool| if b { "on" } else { "off" };
        match (self.at, self.at.and_then(Spot::row).and_then(|i| page.rows.get(i))) {
            (Some(Spot::Back), _) => format!("Back from {}", page.title),
            (_, Some(Row::Act { label, state: State::Switch(b), .. })) => format!("{label}, {}", on(*b)),
            (_, Some(Row::Act { label, state: State::Tick(true), .. })) => format!("{label}, chosen"),
            (_, Some(Row::Act { label, .. })) => label.clone(),
            (_, Some(Row::More { label, .. })) => format!("{label}, submenu"),
            (_, Some(Row::Level { label, value, muted, .. })) => format!("{label}, {value} percent{}", if *muted { ", muted" } else { "" }),
            (Some(Spot::Cell(_, n)), Some(Row::Pick { label, cells, .. })) => format!("{label}, {}", cells.get(n).map_or("", |c| c.name.as_str())),
            _ => page.title.clone(),
        }
    }
}

/// **An icon for a row a program wrote itself**, by its words, in the languages its menus are met in; empty
/// when they say nothing we know.
pub fn icon_for_words(label: &str) -> &'static str {
    const WORDS: &[(&str, &[&str])] = &[
        ("power_settings_new", &["exit", "quit", "shut down", "выход", "выйти", "вихід", "вийти", "закрыть", "закрити", "salir", "cerrar"]),
        ("settings", &["setting", "preference", "option", "configur", "настройк", "параметр", "налаштуван", "ajustes", "opciones", "preferencias"]),
        ("refresh", &["update", "refresh", "restart", "reload", "sync", "обнов", "перезапу", "онов", "actualiz", "reinici"]),
        ("info", &["about", "help", "о программе", "справка", "помощь", "про програму", "довідка", "допомога", "acerca", "ayuda"]),
        ("volume_off", &["mute", "без звука", "выключить звук", "вимкнути звук", "silenciar"]),
        ("volume_up", &["volume", "sound", "audio", "громкость", "звук", "гучність", "volumen", "sonido"]),
        ("notifications", &["notif", "disturb", "уведомл", "не беспокоить", "сповіщен", "molestar"]),
        ("pause", &["pause", "suspend", "пауза", "приостанов", "призупин", "pausa"]),
        ("play_arrow", &["resume", "start", "play", "connect", "продолж", "запуст", "подключ", "відтвор", "під'єдн", "iniciar", "reanudar", "conectar"]),
        ("account_circle", &["account", "sign", "log in", "log out", "profile", "status", "аккаунт", "профиль", "войти", "статус", "обліков", "cuenta", "sesión"]),
        ("folder", &["folder", "file", "browse", "папк", "файл", "теку", "carpeta", "archivo"]),
        ("download", &["download", "загрузк", "завантаж", "descarga"]),
        ("description", &["log", "журнал", "лог", "registro"]),
        ("search", &["search", "find", "scan", "поиск", "найти", "пошук", "buscar", "analizar"]),
        ("screenshot_monitor", &["screenshot", "capture", "скриншот", "снимок", "знімок", "captura"]),
        ("web_asset", &["open", "show", "restore", "window", "открыть", "показать", "развернуть", "відкрити", "показати", "abrir", "mostrar"]),
    ];
    let l = label.to_lowercase();
    // By the start of a word: a "log" is not in "dialog".
    let has = |w: &str| l.match_indices(w).any(|(i, _)| !l[..i].chars().next_back().is_some_and(char::is_alphanumeric));
    WORDS.iter().find(|(_, words)| words.iter().any(|w| has(w))).map_or("", |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Menu<u32> {
        let cells = (0..3).map(|n| Cell { icon: "", text: format!("{}", n + 1), name: format!("Workspace {}", n + 1), chosen: n == 1, enabled: n != 0, act: 30 + n }).collect();
        Menu::new(Face::Icon("apps"), "Player", "2 windows")
            .level("volume_up", "Volume", 40, Some((false, 2)), 1)
            .switch("notifications_off", "Do not disturb", false, 3)
            .rule()
            .rule()
            .row(Row::Pick { icon: "grid_view", label: "Move to workspace".into(), stay: false, cells })
            .more("palette", "Skin", "Amber", Menu::new(Face::None, "Skin", "").tick("", "Amber", true, 10).tick("", "Glass", false, 11))
            .more("palette", "Nothing", "", Menu::default())
            .alarm("close", "End task", 9)
    }

    #[test]
    fn rows_stand_under_one_another_and_answer_where_they_stand() {
        let m = sample();
        assert_eq!(m.rows.len(), 6, "one line, and no page with nothing on it");
        let p = plan(&m, false);
        assert!(p.rows.windows(2).all(|w| w[0].b == w[1].t) && p.rows.last().unwrap().b + PAD == p.h);
        let mid = |b: &Box2| ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0);
        for (i, want) in [(0, Some(Spot::Row(0))), (1, Some(Spot::Row(1))), (2, None), (5, Some(Spot::Row(5)))] {
            let (x, y) = mid(&p.rows[i]);
            assert_eq!(p.at(x, y), want, "row {i}");
        }
        assert_eq!(p.at(p.rows[0].l + 5.0, p.rows[0].t + 5.0), Some(Spot::Mute(0)));
        // Where the cells stand and where they answer is one arithmetic; one that is off does not answer.
        let c = |n| mid(&cell_of(&p.rows[3], 3, n));
        assert_eq!([p.at(c(0).0, c(0).1), p.at(c(2).0, c(2).1)], [None, Some(Spot::Cell(3, 2))]);
    }

    #[test]
    fn it_stands_off_its_band_and_on_the_screen() {
        let screen = Box2::new(0.0, 0.0, 1000.0, 800.0);
        let band = Box2::new(0.0, 760.0, 1000.0, 800.0);
        let (b, from) = place((200.0, 300.0), (990.0, 780.0), Some((Side::Bottom, band)), &screen, 8.0);
        assert_eq!((b.r, b.b, from), (992.0, 752.0, (990.0, 752.0)));
        // A shorter page keeps its foot where the longer one had it.
        assert_eq!(place((200.0, 100.0), (990.0, 780.0), Some((Side::Bottom, band)), &screen, 8.0).0.b, 752.0);
        let (b, _) = place((200.0, 300.0), (900.0, 700.0), None, &screen, 8.0);
        assert_eq!((b.r, b.b), (900.0, 700.0), "on the side there is room");
        let (b, _) = place((200.0, 5000.0), (10.0, 10.0), None, &screen, 8.0);
        assert_eq!((b.t, b.h()), (8.0, 784.0), "cut to the screen");
        // At a scale whose gap is no whole number of anything.
        for u in [0.85, 1.1, 1.15, 1.3, 1.65, 1.95] {
            let full = Box2::new(0.0, 0.0, 1920.0, 1080.0);
            place((9000.0 * u, 9000.0 * u), (10.0, 10.0), None, &full, 8.0 * u);
        }
    }

    #[test]
    fn it_is_worked_from_the_keyboard() {
        let m = sample();
        let mut o = Open::default();
        o.key(&m, Key::Down);
        assert_eq!(o.at, Some(Spot::Row(0)));
        assert_eq!(o.key(&m, Key::Right), Deed::Run { act: 1, value: Some(45), stay: true });
        assert_eq!(o.key(&m, Key::Enter), Deed::Run { act: 2, value: None, stay: true }, "a slider's Enter is its button");
        o.key(&m, Key::Down);
        assert_eq!(o.key(&m, Key::Enter), Deed::Run { act: 3, value: None, stay: true });
        o.key(&m, Key::Down);
        assert_eq!(o.at, Some(Spot::Cell(3, 1)), "past the line, at the chosen cell");
        o.key(&m, Key::Left);
        assert_eq!(o.at, Some(Spot::Cell(3, 1)), "the first one is off");
        o.key(&m, Key::Right);
        assert_eq!(o.key(&m, Key::Enter), Deed::Run { act: 32, value: None, stay: false });
        o.key(&m, Key::Letter('S'));
        assert_eq!((o.at, o.key(&m, Key::Right)), (Some(Spot::Row(4)), Deed::Nothing));
        assert_eq!((&o.trail[..], o.at), (&[4][..], Some(Spot::Row(0))), "a page opened by a key has its first row in hand");
        assert_eq!(o.key(&m, Key::Escape), Deed::Nothing);
        assert_eq!((o.trail.len(), o.at), (0, Some(Spot::Row(4))), "back where it was come from");
        assert_eq!(o.key(&m, Key::Up), Deed::Nothing);
        assert_eq!(o.key(&m, Key::Escape), Deed::Close);
    }

    #[test]
    fn a_press_does_what_it_lands_on_and_a_slider_follows_the_hand() {
        let m = sample();
        let p = plan(&m, false);
        let mut o = Open::default();
        let t = track(&p.rows[0]);
        assert_eq!(o.level_at(&m, t.l + 1.0, t.t + 4.0), Some(0));
        assert_eq!(o.slide(&m, 0, Ok(t.l + t.w() / 4.0)), Deed::Run { act: 1, value: Some(25), stay: true });
        assert_eq!(o.slide(&m, 0, Ok(-500.0)), Deed::Run { act: 1, value: Some(0), stay: true });
        let b = p.rows[4];
        assert_eq!(o.press(&m, b.l + 9.0, b.t + 9.0), Deed::Nothing);
        assert_eq!((&o.trail[..], o.at), (&[4][..], None), "opened by the pointer, nothing is in hand");
        let deep = plan(m.page(&o.trail).0, true);
        assert_eq!(o.press(&m, deep.rows[1].l + 9.0, deep.rows[1].t + 9.0), Deed::Run { act: 11, value: None, stay: true });
        assert_eq!(o.press(&m, deep.head.unwrap().l + 9.0, deep.head.unwrap().t + 9.0), Deed::Nothing);
        assert!(o.trail.is_empty());
    }

    #[test]
    fn a_menu_made_anew_keeps_what_is_still_there() {
        let mut o = Open { trail: vec![4], at: Some(Spot::Row(1)), scroll: 0.0 };
        // A row that comes in above changes the places and not what is open.
        let mut more = sample();
        more.rows.insert(1, Row::Act { icon: "", label: "New".into(), note: String::new(), state: State::None, enabled: true, alarm: false, stay: false, act: 77 });
        o.settle(&sample(), &more);
        assert_eq!((&o.trail[..], o.at), (&[5][..], Some(Spot::Row(1))));
        let mut top = Open { at: Some(Spot::Cell(3, 2)), ..Default::default() };
        top.settle(&sample(), &more);
        assert_eq!(top.at, Some(Spot::Cell(4, 2)));
        let mut short = sample();
        short.rows.truncate(2);
        o.settle(&more, &short);
        assert_eq!((o.trail.len(), o.at), (0, None));
    }

    #[test]
    fn what_was_pressed_is_shown_done_at_once() {
        let mut m = sample();
        m.answer(&[], Spot::Row(0), Some(77));
        m.answer(&[], Spot::Mute(0), None);
        m.answer(&[], Spot::Row(1), None);
        m.answer(&[], Spot::Cell(3, 2), None);
        m.answer(&[4], Spot::Row(1), None);
        assert_eq!([Spot::Mute(0), Spot::Row(1), Spot::Row(5)].map(|s| m.thrown(&[], s)), [Some(1), Some(1), None]);
        assert!(matches!(m.rows[0], Row::Level { value: 77, muted: true, .. }));
        assert!(matches!(m.rows[1], Row::Act { state: State::Switch(true), .. }));
        assert!(matches!(&m.rows[3], Row::Pick { cells, .. } if cells.iter().map(|c| c.chosen).eq([false, false, true])));
        let ticks: Vec<_> = m.page(&[4]).0.rows.iter().map(|r| matches!(r, Row::Act { state: State::Tick(true), .. })).collect();
        assert_eq!(ticks, [false, true]);
    }

    #[test]
    fn a_long_page_turns_to_what_is_pointed_at() {
        let m = (0..40).fold(Menu::default(), |m, i| m.act("", format!("Row {i}"), i));
        let mut o = Open::default();
        o.key(&m, Key::End);
        o.turn_page(&m, None, 300.0);
        let p = plan(&m, false);
        assert_eq!(o.scroll, p.h - 300.0);
        o.turn_page(&m, Some(-10_000.0), 300.0);
        assert_eq!(o.scroll, 0.0);
        // What is pressed is what is seen there.
        o.turn_page(&m, Some(ROW * 3.0), 300.0);
        assert_eq!(o.press(&m, 20.0, PAD + 5.0), Deed::Run { act: 3, value: None, stay: false });
    }

    #[test]
    fn a_programs_own_words_get_an_icon() {
        for (l, i) in [("Quit Discord", "power_settings_new"), ("Настройки…", "settings"), ("Вихід", "power_settings_new"), ("Mute", "volume_off"), ("Dialog", ""), ("Abrir Steam", "web_asset"), ("Check for updates", "refresh")] {
            assert_eq!(icon_for_words(l), i, "{l}");
        }
    }

    #[test]
    fn a_screen_reader_is_told_what_is_pointed_at() {
        let m = sample();
        let said = |at| Open { at: Some(at), ..Default::default() }.said(&m);
        assert_eq!(said(Spot::Row(0)), "Volume, 40 percent");
        assert_eq!(said(Spot::Row(1)), "Do not disturb, off");
        assert_eq!(said(Spot::Cell(3, 2)), "Move to workspace, Workspace 3");
        assert_eq!(said(Spot::Row(4)), "Skin, submenu");
    }
}
