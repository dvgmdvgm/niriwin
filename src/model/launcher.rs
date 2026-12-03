//! **The launcher's data and search** (`.scratch/caelestia-shell/spec.md`, stories 57-69;
//! `research.md` §6): installed programs ranked by an fzf-style fuzzy match, the `>` action
//! palette and the `>calc` calculator. Pure: the shell
//! (`shell::apps`) supplies the programs and the launch counts.

use std::collections::HashMap;

/// caelestia's `maxShown`.
pub const MAX_SHOWN: usize = 7;

/// One installed program, as the shell's AppsFolder lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// The AppsFolder parsing name: an AUMID, `{KnownFolder}\path\app.exe`, or a URL.
    pub id: String,
    pub name: String,
    /// Empty, or a description shown under the name.
    pub detail: String,
}

// ------------------------------------------------------------------ fuzzy matching

// fzf's constants (`src/algo/algo.go`).
const SCORE_MATCH: i32 = 16;
const GAP_START: i32 = -3;
const GAP_EXTENSION: i32 = -1;
const BONUS_BOUNDARY: i32 = 8;
const BONUS_BOUNDARY_WHITE: i32 = 10;
const BONUS_BOUNDARY_DELIMITER: i32 = 9;
const BONUS_NON_WORD: i32 = 8;
const BONUS_CAMEL123: i32 = BONUS_BOUNDARY + GAP_EXTENSION;
const BONUS_CONSECUTIVE: i32 = -(GAP_START + GAP_EXTENSION);
const FIRST_CHAR_MULTIPLIER: i32 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    White,
    Delimiter,
    NonWord,
    Lower,
    Upper,
    Number,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::White
    } else if "/,:;|".contains(c) {
        Class::Delimiter
    } else if c.is_uppercase() {
        Class::Upper
    } else if c.is_numeric() {
        Class::Number
    } else if c.is_alphabetic() {
        Class::Lower
    } else {
        Class::NonWord
    }
}

fn bonus(prev: Class, cur: Class) -> i32 {
    let word = matches!(cur, Class::Lower | Class::Upper | Class::Number);
    if word {
        match prev {
            Class::White => return BONUS_BOUNDARY_WHITE,
            Class::Delimiter => return BONUS_BOUNDARY_DELIMITER,
            Class::NonWord => return BONUS_BOUNDARY,
            _ => {}
        }
    }
    if (prev == Class::Lower && cur == Class::Upper) || (prev != Class::Number && cur == Class::Number) {
        return BONUS_CAMEL123;
    }
    match cur {
        Class::NonWord | Class::Delimiter => BONUS_NON_WORD,
        Class::White => BONUS_BOUNDARY_WHITE,
        _ => 0,
    }
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// One term against `text`, case-insensitively: the best fzf (v2) score of a subsequence
/// match and the matched character positions, or `None`.
fn term(text: &[char], pat: &[char]) -> Option<(i32, Vec<usize>)> {
    let (n, m) = (text.len(), pat.len());
    if m == 0 || m > n {
        return (m == 0).then(|| (0, Vec::new()));
    }
    let lower: Vec<char> = text.iter().map(|&c| fold(c)).collect();
    let bonuses: Vec<i32> = (0..n)
        .map(|j| bonus(if j == 0 { Class::White } else { class(text[j - 1]) }, class(text[j])))
        .collect();
    const NONE: i32 = i32::MIN / 2;
    // score[i][j]: pattern[..=i] matched with pattern[i] at text[j]; run: that run's first bonus;
    // from: where pattern[i-1] sat.
    let mut score = vec![vec![NONE; n]; m];
    let mut run = vec![vec![0; n]; m];
    let mut from = vec![vec![usize::MAX; n]; m];
    for i in 0..m {
        let p = fold(pat[i]);
        // Best (score[i-1][k] + k) over k <= j - 2, for a gap of j - k - 1 >= 1.
        let mut best: (i32, usize) = (NONE, usize::MAX);
        for j in 0..n {
            if i > 0 && j >= 2 && score[i - 1][j - 2] > NONE {
                let v = score[i - 1][j - 2] + (j - 2) as i32;
                if v > best.0 {
                    best = (v, j - 2);
                }
            }
            if lower[j] != p {
                continue;
            }
            let b = bonuses[j];
            if i == 0 {
                score[0][j] = SCORE_MATCH + b * FIRST_CHAR_MULTIPLIER;
                run[0][j] = b;
                continue;
            }
            // After a gap: gap cost is GAP_START + (g - 1) * GAP_EXTENSION.
            if best.0 > NONE {
                let g = (j - best.1 - 1) as i32;
                let v = score[i - 1][best.1] + GAP_START + (g - 1) * GAP_EXTENSION + SCORE_MATCH + b;
                if v > score[i][j] {
                    (score[i][j], run[i][j], from[i][j]) = (v, b, best.1);
                }
            }
            // Consecutive with the previous letter.
            if j >= 1 && score[i - 1][j - 1] > NONE {
                let mut first = run[i - 1][j - 1];
                if b >= BONUS_BOUNDARY && b > first {
                    first = b;
                }
                let v = score[i - 1][j - 1] + SCORE_MATCH + b.max(first).max(BONUS_CONSECUTIVE);
                if v >= score[i][j] {
                    (score[i][j], run[i][j], from[i][j]) = (v, first, j - 1);
                }
            }
        }
    }
    let (mut j, s) = (0..n).map(|j| (j, score[m - 1][j])).max_by_key(|&(j, s)| (s, std::cmp::Reverse(j)))?;
    if s <= NONE {
        return None;
    }
    let mut pos = vec![0; m];
    for i in (0..m).rev() {
        pos[i] = j;
        j = from[i][j];
    }
    Some((s, pos))
}

/// The whole query against `text`: every whitespace-separated term must match; scores add.
/// `None` when a term does not match. An empty query matches with score 0.
fn fuzzy(text: &str, query: &str) -> Option<(i32, Vec<usize>)> {
    let chars: Vec<char> = text.chars().collect();
    let mut total = 0;
    let mut all = Vec::new();
    for t in query.split_whitespace() {
        let (s, p) = term(&chars, &t.chars().collect::<Vec<_>>())?;
        total += s;
        all.extend(p);
    }
    all.sort_unstable();
    all.dedup();
    Some((total, all))
}

/// The character positions of `name` that `query` matched, for highlighting.
pub fn positions(name: &str, query: &str) -> Vec<usize> {
    fuzzy(name, query).map(|(_, p)| p).unwrap_or_default()
}

/// Indices into `apps`, best first, at most `limit`. A query ranks by fuzzy score, then
/// launch count, then the shorter name; an empty query lists by launch count, then name.
pub fn search(apps: &[App], counts: &HashMap<String, u32>, query: &str, limit: usize) -> Vec<usize> {
    let count = |a: &App| counts.get(&a.id).copied().unwrap_or(0);
    let typed = !query.trim().is_empty();
    let mut hits: Vec<(i32, usize)> =
        apps.iter().enumerate().filter_map(|(i, a)| fuzzy(&a.name, query).map(|(s, _)| (s, i))).collect();
    hits.sort_by(|&(sa, a), &(sb, b)| {
        let (a, b) = (&apps[a], &apps[b]);
        let len = |x: &App| if typed { x.name.chars().count() } else { 0 };
        sb.cmp(&sa)
            .then(count(b).cmp(&count(a)))
            .then(len(a).cmp(&len(b)))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    hits.into_iter().take(limit).map(|(_, i)| i).collect()
}

/// `names` filtered and ranked by `query` (score, then the given order).
fn rank<'a>(names: impl Iterator<Item = &'a str>, query: &str) -> Vec<usize> {
    let mut hits: Vec<(i32, usize)> =
        names.enumerate().filter_map(|(i, n)| fuzzy(n, query).map(|(s, _)| (s, i))).collect();
    hits.sort_by_key(|&(s, i)| (-s, i));
    hits.into_iter().map(|(_, i)| i).collect()
}

// ------------------------------------------------------------------ actions

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionId {
    Calc,
    Lock,
    Sleep,
    Settings,
    Shutdown,
    Reboot,
    Logout,
}

/// Every action in list order; the dangerous ones last.
pub const ACTIONS: [ActionId; 7] = [
    ActionId::Calc,
    ActionId::Lock,
    ActionId::Sleep,
    ActionId::Settings,
    ActionId::Shutdown,
    ActionId::Reboot,
    ActionId::Logout,
];

impl ActionId {
    /// (id, Material Symbols icon, name, description)
    fn row(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            ActionId::Calc => ("calc", "calculate", "Calculator", "Do simple math equations"),
            ActionId::Lock => ("lock", "lock", "Lock", "Lock the current session"),
            ActionId::Sleep => ("sleep", "bedtime", "Sleep", "Suspend then hibernate"),
            ActionId::Settings => ("settings", "settings", "Settings", "Open NiriWin's configurator"),
            ActionId::Shutdown => ("shutdown", "power_settings_new", "Shutdown", "Shut down the system"),
            ActionId::Reboot => ("reboot", "cached", "Reboot", "Restart the system"),
            ActionId::Logout => ("logout", "logout", "Logout", "Sign out of the current session"),
        }
    }
    pub fn id(self) -> &'static str {
        self.row().0
    }
    pub fn icon(self) -> &'static str {
        self.row().1
    }
    pub fn name(self) -> &'static str {
        self.row().2
    }
    pub fn description(self) -> &'static str {
        self.row().3
    }
    pub fn dangerous(self) -> bool {
        matches!(self, ActionId::Shutdown | ActionId::Reboot | ActionId::Logout)
    }
    /// The new query for an "autocomplete" action (`>calc `); `None`
    /// for an action that runs.
    pub fn rewrite(self) -> Option<String> {
        matches!(self, ActionId::Calc).then(|| format!(">{} ", self.id()))
    }
}

// ------------------------------------------------------------------ the view model

/// One row of the launcher's list.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// An index into the `apps` passed to [`items`].
    App(usize),
    Action(ActionId),
    Calc(Result<f64, String>),
}

/// What the launcher lists for `query`: programs, or with a leading `>` the action palette
/// and its `calc` sub-list. At most `limit` rows.
pub fn items(apps: &[App], counts: &HashMap<String, u32>, query: &str, dangerous: bool, limit: usize) -> Vec<Item> {
    let Some(rest) = query.strip_prefix('>') else {
        return search(apps, counts, query, limit).into_iter().map(Item::App).collect();
    };
    let rest = rest.trim_start();
    let out: Vec<Item> = if let Some(expr) = rest.strip_prefix("calc ") {
        vec![Item::Calc(calc(expr))]
    } else {
        let shown: Vec<ActionId> = ACTIONS.iter().copied().filter(|a| dangerous || !a.dangerous()).collect();
        rank(shown.iter().map(|a| a.name()), rest).into_iter().map(|i| Item::Action(shown[i])).collect()
    };
    out.into_iter().take(limit).collect()
}

// ------------------------------------------------------------------ calculator

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Name(String),
    Op(char),
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let start = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            // An exponent only when digits follow: `2e` is 2 times e.
            if i < c.len() && (c[i] == 'e' || c[i] == 'E') {
                let mut k = i + 1;
                if k < c.len() && (c[k] == '+' || c[k] == '-') {
                    k += 1;
                }
                if k < c.len() && c[k].is_ascii_digit() {
                    i = k;
                    while i < c.len() && c[i].is_ascii_digit() {
                        i += 1;
                    }
                }
            }
            let text: String = c[start..i].iter().collect();
            out.push(Tok::Num(text.parse().map_err(|_| format!("Bad number '{text}'"))?));
        } else if ch.is_ascii_alphabetic() {
            let start = i;
            while i < c.len() && c[i].is_ascii_alphanumeric() {
                i += 1;
            }
            out.push(Tok::Name(c[start..i].iter().collect::<String>().to_ascii_lowercase()));
        } else if "+-*/^%(),".contains(ch) {
            out.push(Tok::Op(ch));
            i += 1;
        } else {
            return Err(format!("Unexpected '{ch}'"));
        }
    }
    Ok(out)
}

struct Parser {
    t: Vec<Tok>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn op(&self, c: char) -> bool {
        self.peek() == Some(&Tok::Op(c))
    }
    fn starts_operand(t: Option<&Tok>) -> bool {
        matches!(t, Some(Tok::Num(_) | Tok::Name(_) | Tok::Op('(')))
    }
    fn expr(&mut self) -> Result<f64, String> {
        let mut v = self.term()?;
        loop {
            if self.op('+') {
                self.i += 1;
                v += self.term()?;
            } else if self.op('-') {
                self.i += 1;
                v -= self.term()?;
            } else {
                return Ok(v);
            }
        }
    }
    fn term(&mut self) -> Result<f64, String> {
        let mut v = self.unary()?;
        loop {
            match self.peek() {
                Some(Tok::Op('*')) => {
                    self.i += 1;
                    v *= self.unary()?;
                }
                Some(Tok::Op('/')) => {
                    self.i += 1;
                    v /= self.unary()?;
                }
                // A `%` that reaches here has an operand after it: modulo.
                Some(Tok::Op('%')) => {
                    self.i += 1;
                    v %= self.unary()?;
                }
                t if Self::starts_operand(t) => v *= self.power()?,
                _ => return Ok(v),
            }
        }
    }
    fn unary(&mut self) -> Result<f64, String> {
        if self.op('-') {
            self.i += 1;
            return Ok(-self.unary()?);
        }
        if self.op('+') {
            self.i += 1;
            return self.unary();
        }
        self.power()
    }
    fn power(&mut self) -> Result<f64, String> {
        let base = self.postfix()?;
        if self.op('^') {
            self.i += 1;
            return Ok(base.powf(self.unary()?));
        }
        Ok(base)
    }
    fn postfix(&mut self) -> Result<f64, String> {
        let mut v = self.primary()?;
        while self.op('%') && !Self::starts_operand(self.t.get(self.i + 1)) {
            self.i += 1;
            v /= 100.0;
        }
        Ok(v)
    }
    fn primary(&mut self) -> Result<f64, String> {
        let t = self.peek().cloned().ok_or("Unexpected end")?;
        self.i += 1;
        match t {
            Tok::Num(n) => Ok(n),
            Tok::Op('(') => {
                let v = self.expr()?;
                if !self.op(')') {
                    return Err("Missing ')'".into());
                }
                self.i += 1;
                Ok(v)
            }
            Tok::Op(c) => Err(format!("Unexpected '{c}'")),
            Tok::Name(n) => match n.as_str() {
                "pi" => Ok(std::f64::consts::PI),
                "e" => Ok(std::f64::consts::E),
                _ => self.call(&n),
            },
        }
    }
    fn call(&mut self, f: &str) -> Result<f64, String> {
        let one: Option<fn(f64) -> f64> = match f {
            "sqrt" => Some(f64::sqrt),
            "abs" => Some(f64::abs),
            "ln" => Some(f64::ln),
            "log" => Some(f64::log10),
            "log2" => Some(f64::log2),
            "exp" => Some(f64::exp),
            "sin" => Some(f64::sin),
            "cos" => Some(f64::cos),
            "tan" => Some(f64::tan),
            "asin" => Some(f64::asin),
            "acos" => Some(f64::acos),
            "atan" => Some(f64::atan),
            "floor" => Some(f64::floor),
            "ceil" => Some(f64::ceil),
            "round" => Some(f64::round),
            "min" | "max" => None,
            _ => return Err(format!("Unknown name '{f}'")),
        };
        if !self.op('(') {
            return Err(format!("Expected '(' after {f}"));
        }
        self.i += 1;
        let mut args = Vec::new();
        if !self.op(')') {
            loop {
                args.push(self.expr()?);
                if !self.op(',') {
                    break;
                }
                self.i += 1;
            }
        }
        if !self.op(')') {
            return Err("Missing ')'".into());
        }
        self.i += 1;
        match (one, args.as_slice()) {
            (Some(g), [x]) => Ok(g(*x)),
            (None, [_, ..]) if f == "min" => Ok(args.iter().copied().fold(f64::INFINITY, f64::min)),
            (None, [_, ..]) => Ok(args.iter().copied().fold(f64::NEG_INFINITY, f64::max)),
            _ => Err(format!("Wrong number of arguments to {f}")),
        }
    }
}

/// Evaluates a simple maths expression. See the module tests for the grammar.
pub fn calc(expr: &str) -> Result<f64, String> {
    let t = lex(expr)?;
    if t.is_empty() {
        return Err("Empty expression".into());
    }
    let mut p = Parser { t, i: 0 };
    let v = p.expr()?;
    if let Some(t) = p.peek() {
        return Err(match t {
            Tok::Op(c) => format!("Unexpected '{c}'"),
            _ => "Unexpected input".into(),
        });
    }
    if !v.is_finite() {
        return Err("Undefined".into());
    }
    Ok(v)
}

/// Up to 10 significant digits, no trailing zeros, no thousands separators; scientific
/// notation outside 1e-5..1e15.
pub fn format(v: f64) -> String {
    let sci = format!("{v:.9e}");
    let Some((mantissa, exp)) = sci.split_once('e') else {
        return sci; // inf / NaN
    };
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    let out = if (-5..15).contains(&exp) {
        trim(&format!("{v:.prec$}", prec = (9 - exp).max(0) as usize))
    } else {
        format!("{}e{exp}", trim(mantissa))
    };
    if out == "-0" {
        "0".into()
    } else {
        out
    }
}
