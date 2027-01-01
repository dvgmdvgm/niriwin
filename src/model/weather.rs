//! **The dashboard's weather card and the uptime line** (`.scratch/caelestia-shell/spec.md`,
//! stories 44-46): wttr.in's `?format=j1` reply read into [`Weather`], its weather code mapped
//! to a Material Symbols name the way caelestia does, and the uptime written like caelestia's
//! "up 1 hour, 23 minutes". Pure: the bytes arrive from the shell's WinHTTP worker
//! (`shell::sysinfo`).

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub temp_c: f32,
    pub feels_c: f32,
    /// wttr.in's own words for it ("Partly cloudy").
    pub condition: String,
    /// The WWO weather code, and its Material Symbols icon name.
    pub code: u16,
    pub icon: &'static str,
    pub humidity: u8,
    pub wind_kmh: f32,
    /// A 16-point compass direction ("SW").
    pub wind_dir: String,
    pub high_c: f32,
    pub low_c: f32,
    pub area: String,
    /// The minutes of the day the sun rises and sets.
    pub sun: Option<(u32, u32)>,
}

/// A j1 reply as the card reads it; `None` for anything else (an error page, a cut-off body).
pub fn parse(text: &str) -> Option<Weather> {
    let root = Json::parse(text)?;
    let now = root.get("current_condition")?.at(0)?;
    let today = root.get("weather")?.at(0)?;
    let num = |v: &Json, k: &str| v.get(k)?.str()?.trim().parse::<f32>().ok();
    let text_of = |v: &Json, k: &str| Some(v.get(k)?.at(0)?.get("value")?.str()?.to_string());
    let code = now.get("weatherCode")?.str()?.trim().parse().ok()?;
    let astro = today.get("astronomy").and_then(|a| a.at(0));
    let minutes = |k: &str| clock(astro?.get(k)?.str()?);
    let observed = now.get("localObsDateTime").and_then(Json::str).and_then(|s| s.split_once(' ')).and_then(|(_, t)| clock(t));
    // Day when the observation falls between today's sunrise and sunset; day when unknown.
    let day = match (observed, minutes("sunrise"), minutes("sunset")) {
        (Some(t), Some(rise), Some(set)) => t >= rise && t < set,
        _ => true,
    };
    Some(Weather {
        temp_c: num(now, "temp_C")?,
        feels_c: num(now, "FeelsLikeC")?,
        condition: text_of(now, "weatherDesc").unwrap_or_default().trim().to_string(),
        code,
        icon: icon(code, day),
        humidity: num(now, "humidity").map_or(0, |h| h.clamp(0.0, 100.0) as u8),
        wind_kmh: num(now, "windspeedKmph").unwrap_or(0.0),
        wind_dir: now.get("winddir16Point").and_then(Json::str).unwrap_or_default().to_string(),
        high_c: num(today, "maxtempC")?,
        low_c: num(today, "mintempC")?,
        area: root.get("nearest_area").and_then(|a| a.at(0)).and_then(|a| text_of(a, "areaName")).unwrap_or_default(),
        sun: minutes("sunrise").zip(minutes("sunset")),
    })
}

/// "07:41 AM" as minutes after midnight.
fn clock(t: &str) -> Option<u32> {
    let (hm, half) = t.trim().split_once(' ')?;
    let (h, m) = hm.split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    let h = match half {
        "AM" => h % 12,
        "PM" => h % 12 + 12,
        _ => return None,
    };
    Some(h * 60 + m)
}

/// A WWO weather code as a Material Symbols icon name, after caelestia's map; unknown codes
/// are a cloud.
pub fn icon(code: u16, day: bool) -> &'static str {
    match code {
        113 if day => "clear_day",
        113 => "clear_night",
        116 if day => "partly_cloudy_day",
        116 => "partly_cloudy_night",
        143 | 248 | 260 => "foggy",
        200 | 386 | 389 | 392 | 395 => "thunderstorm",
        176 | 263 | 266 | 281 | 284 | 293 | 296 | 299 | 302 | 305 | 308 | 311 | 314 | 353 | 356 | 359 => "rainy",
        179 | 182 | 185 | 227 | 230 | 317 | 320 | 323 | 326 | 329 | 332 | 335 | 338 | 350 | 362 | 365 | 368 | 371 | 374 | 377 => {
            "weather_snowy"
        }
        _ => "cloud",
    }
}

/// Seconds since boot as caelestia writes it: the two largest units, the second left out
/// when it is zero.
pub fn uptime(secs: u64) -> String {
    let (d, h, m) = (secs / 86400, secs / 3600 % 24, secs / 60 % 60);
    let unit = |n: u64, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let (a, b) = if d > 0 {
        (unit(d, "day"), (h > 0).then(|| unit(h, "hour")))
    } else if h > 0 {
        (unit(h, "hour"), (m > 0).then(|| unit(m, "minute")))
    } else {
        (unit(m, "minute"), None)
    };
    match b {
        Some(b) => format!("up {a}, {b}"),
        None => format!("up {a}"),
    }
}

// ------------------------------------------------------------------------------- JSON

/// Just enough JSON for a j1 reply and a line of [`crate::model::lent`]. shortcut: `\u` escapes outside
/// the BMP are replaced; a text that needs more is still `None`, never a panic.
pub(crate) enum Json {
    Text(String),
    Num(f64),
    Yes,
    Other,
    List(Vec<Json>),
    Map(BTreeMap<String, Json>),
}

impl Json {
    pub(crate) fn parse(text: &str) -> Option<Json> {
        let mut p = Parser { s: text.as_bytes(), i: 0, depth: 0 };
        let v = p.value()?;
        p.ws();
        (p.i == p.s.len()).then_some(v)
    }

    pub(crate) fn get(&self, k: &str) -> Option<&Json> {
        match self {
            Json::Map(m) => m.get(k),
            _ => None,
        }
    }

    fn at(&self, i: usize) -> Option<&Json> {
        match self {
            Json::List(l) => l.get(i),
            _ => None,
        }
    }

    pub(crate) fn num(&self) -> Option<f64> {
        match self {
            Json::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn str(&self) -> Option<&str> {
        match self {
            Json::Text(s) => Some(s),
            _ => None,
        }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: u32,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        let hit = self.s.get(self.i) == Some(&c);
        self.i += hit as usize;
        hit
    }

    fn value(&mut self) -> Option<Json> {
        self.ws();
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let v = match *self.s.get(self.i)? {
            b'{' => {
                self.i += 1;
                let mut m = BTreeMap::new();
                if !self.eat(b'}') {
                    loop {
                        self.ws();
                        let k = self.string()?;
                        if !self.eat(b':') {
                            return None;
                        }
                        m.insert(k, self.value()?);
                        if self.eat(b'}') {
                            break;
                        }
                        if !self.eat(b',') {
                            return None;
                        }
                    }
                }
                Json::Map(m)
            }
            b'[' => {
                self.i += 1;
                let mut l = Vec::new();
                if !self.eat(b']') {
                    loop {
                        l.push(self.value()?);
                        if self.eat(b']') {
                            break;
                        }
                        if !self.eat(b',') {
                            return None;
                        }
                    }
                }
                Json::List(l)
            }
            b'"' => Json::Text(self.string()?),
            _ => {
                let start = self.i;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || b"+-.".contains(c)) {
                    self.i += 1;
                }
                if self.i == start {
                    return None;
                }
                match std::str::from_utf8(&self.s[start..self.i]).ok()? {
                    "true" => Json::Yes,
                    w => w.parse().map_or(Json::Other, Json::Num),
                }
            }
        };
        self.depth -= 1;
        Some(v)
    }

    fn string(&mut self) -> Option<String> {
        if self.s.get(self.i) != Some(&b'"') {
            return None;
        }
        self.i += 1;
        let mut out = Vec::new();
        loop {
            match *self.s.get(self.i)? {
                b'"' => break,
                b'\\' => {
                    self.i += 1;
                    let c = *self.s.get(self.i)?;
                    match c {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' | b'f' => {}
                        b'u' => {
                            let hex = std::str::from_utf8(self.s.get(self.i + 1..self.i + 5)?).ok()?;
                            let ch = char::from_u32(u32::from_str_radix(hex, 16).ok()?).unwrap_or('\u{FFFD}');
                            out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                            self.i += 4;
                        }
                        _ => out.push(c),
                    }
                }
                c => out.push(c),
            }
            self.i += 1;
        }
        self.i += 1;
        String::from_utf8(out).ok()
    }
}
