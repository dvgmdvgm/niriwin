//! The tray's wire, pure: what `Shell_NotifyIcon` and `Shell_NotifyIconGetRect` put into
//! `WM_COPYDATA`, what an icon's owner expects back as callbacks, and how the icon set
//! merges (research-windows-shell.md §1.4, §1.8, §1.10).
//!
//! Everything arrives from other processes, so every read is bounds-checked: a malformed
//! copy is refused, never a panic on the tray thread. Handles travel as 32 bits whatever
//! the bitness of the sender; the shell widens them.

/// `dwData == 1` opens with this (Geoff Chappell). Read and reported, never checked:
/// ManagedShell does not check it either, and refusing a real icon over it would cost more
/// than accepting noise.
pub const SIGNATURE: u32 = 0x3475_3423;

pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIM_SETFOCUS: u32 = 3;
pub const NIM_SETVERSION: u32 = 4;

pub const NIF_MESSAGE: u32 = 0x1;
pub const NIF_ICON: u32 = 0x2;
pub const NIF_TIP: u32 = 0x4;
pub const NIF_STATE: u32 = 0x8;
pub const NIF_INFO: u32 = 0x10;
pub const NIF_GUID: u32 = 0x20;

pub const NIS_HIDDEN: u32 = 0x1;
pub const NIS_SHAREDICON: u32 = 0x2;

/// `NOTIFYICONDATAW` starts here, after the signature and `dwMessage`.
const N: usize = 8;
/// The payload without `hBalloonIcon`, and with it.
const SHORT: usize = N + 952;
const LONG: usize = N + 956;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotifyData {
    pub signature: u32,
    pub message: u32,
    pub hwnd: u32,
    pub uid: u32,
    pub flags: u32,
    pub callback: u32,
    pub hicon: u32,
    pub tip: String,
    pub state: u32,
    pub state_mask: u32,
    pub info: String,
    /// `uTimeout` / `uVersion`: the version for `NIM_SETVERSION`.
    pub version: u32,
    pub info_title: String,
    pub info_flags: u32,
    pub guid: [u8; 16],
    pub balloon_icon: Option<u32>,
}

fn u32_at(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

/// A `WCHAR[chars]` array, up to its first NUL or its end.
fn wstr_at(b: &[u8], off: usize, chars: usize) -> Option<String> {
    let raw = b.get(off..off + 2 * chars)?;
    let units: Vec<u16> = raw
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// `dwData == 1`: `Shell_NotifyIcon`'s payload, or `None` if it is too short to be one.
pub fn parse_notify(b: &[u8]) -> Option<NotifyData> {
    if b.len() < SHORT {
        return None;
    }
    Some(NotifyData {
        signature: u32_at(b, 0)?,
        message: u32_at(b, 4)?,
        hwnd: u32_at(b, N + 4)?,
        uid: u32_at(b, N + 8)?,
        flags: u32_at(b, N + 12)?,
        callback: u32_at(b, N + 16)?,
        hicon: u32_at(b, N + 20)?,
        tip: wstr_at(b, N + 24, 128)?,
        state: u32_at(b, N + 280)?,
        state_mask: u32_at(b, N + 284)?,
        info: wstr_at(b, N + 288, 256)?,
        version: u32_at(b, N + 800)?,
        info_title: wstr_at(b, N + 804, 64)?,
        info_flags: u32_at(b, N + 932)?,
        guid: b.get(N + 936..N + 952)?.try_into().ok()?,
        balloon_icon: if b.len() >= LONG { u32_at(b, N + 952) } else { None },
    })
}

/// The copy forwarded to Explorer: the same bytes with `NIF_INFO` cleared, so its hidden
/// tray keeps the icon but raises no toast of its own - balloons are the frame's.
pub fn without_info(b: &[u8]) -> Vec<u8> {
    let mut out = b.to_vec();
    if out.len() >= SHORT {
        let flags = u32_at(&out, N + 12).unwrap_or(0) & !NIF_INFO;
        out[N + 12..N + 16].copy_from_slice(&flags.to_le_bytes());
    }
    out
}

/// `dwData == 3`: `WINNOTIFYICONIDENTIFIER`, 40 bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct IconIdentifier {
    /// 1 asks for (left, top), 2 for (right, bottom).
    pub message: i32,
    pub hwnd: u32,
    pub uid: u32,
    pub guid: [u8; 16],
}

pub fn parse_identifier(b: &[u8]) -> Option<IconIdentifier> {
    if b.len() < 40 {
        return None;
    }
    Some(IconIdentifier {
        message: u32_at(b, 4)? as i32,
        hwnd: u32_at(b, 16)?,
        uid: u32_at(b, 20)?,
        guid: b.get(24..40)?.try_into().ok()?,
    })
}

/// `MAKELPARAM(a, b)`, zero-extended, as Win32 builds it.
fn makelong(a: i32, b: i32) -> u32 {
    (a as u16 as u32) | ((b as u16 as u32) << 16)
}

/// The answer to one half of `Shell_NotifyIconGetRect`; `None` for a message it never sends.
pub fn rect_reply(message: i32, l: i32, t: i32, r: i32, b: i32) -> Option<isize> {
    match message {
        1 => Some(makelong(l, t) as isize),
        2 => Some(makelong(r, b) as isize),
        _ => None,
    }
}

/// `(wParam, lParam)` for one callback: version 0/3 send the id and the event, version 4
/// the screen anchor and `MAKELPARAM(event, id)`.
pub fn pack(version: u32, uid: u32, event: u32, x: i32, y: i32) -> (usize, isize) {
    if version >= 4 {
        (makelong(x, y) as usize, makelong(event as i32, uid as i32) as isize)
    } else {
        (uid as usize, event as isize)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

const WM_MOUSEMOVE: u32 = 0x200;
const WM_MOUSEHOVER: u32 = 0x2A1;
const WM_MOUSELEAVE: u32 = 0x2A3;
const WM_CONTEXTMENU: u32 = 0x7B;
const NIN_SELECT: u32 = 0x400;
const NIN_POPUPOPEN: u32 = 0x406;
const NIN_POPUPCLOSE: u32 = 0x407;

/// The callbacks Explorer sends for one click, in order: down (or double-click), up, then
/// `NIN_SELECT` / `WM_CONTEXTMENU` from version 3 on (Explorer does it for 3 too).
pub fn click_events(version: u32, uid: u32, button: Button, double: bool, x: i32, y: i32) -> Vec<(usize, isize)> {
    // WM_xBUTTONDOWN, then UP and DBLCLK follow it.
    let down = match button {
        Button::Left => 0x201,
        Button::Right => 0x204,
        Button::Middle => 0x207,
    };
    let mut ev = vec![if double { down + 2 } else { down }, down + 1];
    if version >= 3 {
        match button {
            Button::Left => ev.push(NIN_SELECT),
            Button::Right => ev.push(WM_CONTEXTMENU),
            Button::Middle => {}
        }
    }
    ev.into_iter().map(|e| pack(version, uid, e, x, y)).collect()
}

/// Entering: a move and a hover, plus `NIN_POPUPOPEN` for version 4. Leaving: the leave,
/// plus `NIN_POPUPCLOSE`.
pub fn hover_events(version: u32, uid: u32, entering: bool, x: i32, y: i32) -> Vec<(usize, isize)> {
    let mut ev = if entering { vec![WM_MOUSEMOVE, WM_MOUSEHOVER] } else { vec![WM_MOUSELEAVE] };
    if version >= 4 {
        ev.push(if entering { NIN_POPUPOPEN } else { NIN_POPUPCLOSE });
    }
    ev.into_iter().map(|e| pack(version, uid, e, x, y)).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    /// Ours, stable for the icon's life; never reused.
    pub key: u64,
    pub hwnd: u32,
    pub uid: u32,
    pub guid: [u8; 16],
    pub callback: u32,
    pub hicon: u32,
    pub tip: String,
    pub version: u32,
    /// The app hid it (`NIS_HIDDEN`), not the user.
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Balloon {
    pub key: u64,
    pub title: String,
    pub text: String,
    pub flags: u32,
}

/// What one message did to the store.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Applied {
    /// What the tray answers the app (1 or 0).
    pub accepted: bool,
    pub changed: bool,
    /// `NIF_ICON` arrived: the image must be read again from the handle, now.
    pub icon: bool,
    pub removed: bool,
    pub key: Option<u64>,
    pub balloon: Option<Balloon>,
}

#[derive(Clone, Debug, Default)]
pub struct Store {
    pub icons: Vec<Icon>,
    next: u64,
}

fn empty(guid: &[u8; 16]) -> bool {
    guid.iter().all(|&b| b == 0)
}

impl Store {
    /// Identity: an equal non-empty GUID, or the same (window, id).
    pub fn find(&self, hwnd: u32, uid: u32, guid: &[u8; 16]) -> Option<&Icon> {
        self.position(hwnd, uid, guid).map(|i| &self.icons[i])
    }

    fn position(&self, hwnd: u32, uid: u32, guid: &[u8; 16]) -> Option<usize> {
        if !empty(guid) {
            if let Some(i) = self.icons.iter().position(|i| &i.guid == guid) {
                return Some(i);
            }
        }
        self.icons.iter().position(|i| i.hwnd == hwnd && i.uid == uid)
    }

    pub fn apply(&mut self, d: &NotifyData) -> Applied {
        // The GUID is only meaningful when flagged; otherwise the bytes are whatever.
        let guid = if d.flags & NIF_GUID != 0 { d.guid } else { [0; 16] };
        let found = self.position(d.hwnd, d.uid, &guid);
        match d.message {
            NIM_ADD | NIM_MODIFY => {
                let (i, added) = match found {
                    Some(i) => (i, false),
                    None if d.hwnd == 0 => return Applied::default(),
                    None => {
                        self.next += 1;
                        self.icons.push(Icon {
                            key: self.next,
                            hwnd: d.hwnd,
                            uid: d.uid,
                            guid,
                            callback: 0,
                            hicon: 0,
                            tip: String::new(),
                            version: 0,
                            hidden: false,
                        });
                        (self.icons.len() - 1, true)
                    }
                };
                let icon = &mut self.icons[i];
                let before = icon.clone();
                if d.hwnd != 0 {
                    icon.hwnd = d.hwnd;
                }
                if d.flags & NIF_MESSAGE != 0 {
                    icon.callback = d.callback;
                }
                if d.flags & NIF_ICON != 0 {
                    icon.hicon = d.hicon;
                }
                if d.flags & NIF_TIP != 0 {
                    icon.tip = d.tip.clone();
                }
                if d.flags & NIF_STATE != 0 && d.state_mask & NIS_HIDDEN != 0 {
                    icon.hidden = d.state & NIS_HIDDEN != 0;
                }
                let balloon = (d.flags & NIF_INFO != 0 && !d.info.is_empty()).then(|| Balloon {
                    key: icon.key,
                    title: d.info_title.clone(),
                    text: d.info.clone(),
                    flags: d.info_flags,
                });
                let image = d.flags & NIF_ICON != 0;
                Applied {
                    // Explorer fails a modify of an icon it does not know; we keep it anyway.
                    accepted: !(added && d.message == NIM_MODIFY),
                    changed: added || image || *icon != before,
                    icon: image,
                    removed: false,
                    key: Some(icon.key),
                    balloon,
                }
            }
            NIM_DELETE => match found {
                Some(i) => {
                    let key = self.icons.remove(i).key;
                    Applied { accepted: true, changed: true, removed: true, key: Some(key), ..Default::default() }
                }
                None => Applied::default(),
            },
            NIM_SETVERSION => match found {
                Some(i) => {
                    let icon = &mut self.icons[i];
                    let changed = icon.version != d.version;
                    icon.version = d.version;
                    Applied { accepted: true, changed, key: Some(icon.key), ..Default::default() }
                }
                None => Applied::default(),
            },
            NIM_SETFOCUS => Applied { accepted: true, key: found.map(|i| self.icons[i].key), ..Default::default() },
            _ => Applied::default(),
        }
    }

    /// Drops every icon whose window `alive` refuses; returns their keys.
    pub fn retain(&mut self, alive: impl Fn(u32) -> bool) -> Vec<u64> {
        let gone: Vec<u64> = self.icons.iter().filter(|i| !alive(i.hwnd)).map(|i| i.key).collect();
        self.icons.retain(|i| alive(i.hwnd));
        gone
    }
}

/// Explorer's work area on one monitor, given its taskbar's rect there: the monitor minus
/// the edge the bar is docked to. A bar that is not wholly inside the monitor (auto-hidden,
/// or another monitor's) reserves nothing. Rects are (left, top, right, bottom).
pub fn work_without(monitor: (i32, i32, i32, i32), bar: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let (ml, mt, mr, mb) = monitor;
    let (bl, bt, br, bb) = bar;
    if bl < ml || bt < mt || br > mr || bb > mb || bl >= br || bt >= bb {
        return monitor;
    }
    if br - bl >= bb - bt {
        // Horizontal: docked to whichever edge it is nearer.
        if bt - mt <= mb - bb { (ml, bb, mr, mb) } else { (ml, mt, mr, bt) }
    } else if bl - ml <= mr - br {
        (br, mt, mr, mb)
    } else {
        (ml, mt, bl, mb)
    }
}
