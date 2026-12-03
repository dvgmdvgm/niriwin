//! The tray's wire: `WM_COPYDATA` payloads parsed byte-wise, the callback packing, the
//! click sequences, and the icon store's merge rules (research-windows-shell.md §1.4, §1.8).

use niriwin::model::tray_wire::*;

const GUID_A: [u8; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];

fn put_u32(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_str(b: &mut [u8], off: usize, s: &str) {
    for (i, u) in s.encode_utf16().enumerate() {
        b[off + 2 * i..off + 2 * i + 2].copy_from_slice(&u.to_le_bytes());
    }
}

/// A `SHELLTRAYDATA` exactly as shell32 lays it out (offsets relative to the start).
#[derive(Clone, Default)]
struct P {
    message: u32,
    hwnd: u32,
    uid: u32,
    flags: u32,
    callback: u32,
    hicon: u32,
    tip: &'static str,
    state: u32,
    mask: u32,
    info: &'static str,
    version: u32,
    title: &'static str,
    info_flags: u32,
    guid: [u8; 16],
    balloon_icon: Option<u32>,
}

fn bytes(p: &P) -> Vec<u8> {
    let mut b = vec![0u8; if p.balloon_icon.is_some() { 964 } else { 960 }];
    put_u32(&mut b, 0, SIGNATURE);
    put_u32(&mut b, 4, p.message);
    let n = 8;
    put_u32(&mut b, n, 956);
    put_u32(&mut b, n + 4, p.hwnd);
    put_u32(&mut b, n + 8, p.uid);
    put_u32(&mut b, n + 12, p.flags);
    put_u32(&mut b, n + 16, p.callback);
    put_u32(&mut b, n + 20, p.hicon);
    put_str(&mut b, n + 24, p.tip);
    put_u32(&mut b, n + 280, p.state);
    put_u32(&mut b, n + 284, p.mask);
    put_str(&mut b, n + 288, p.info);
    put_u32(&mut b, n + 800, p.version);
    put_str(&mut b, n + 804, p.title);
    put_u32(&mut b, n + 932, p.info_flags);
    b[n + 936..n + 952].copy_from_slice(&p.guid);
    if let Some(h) = p.balloon_icon {
        put_u32(&mut b, n + 952, h);
    }
    b
}

fn data(p: &P) -> NotifyData {
    parse_notify(&bytes(p)).expect("well-formed payload parses")
}

#[test]
fn every_field_is_read_at_its_offset() {
    let p = P {
        message: NIM_MODIFY,
        hwnd: 0x0012_3456,
        uid: 7,
        flags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_INFO | NIF_GUID,
        callback: 0x8001,
        hicon: 0xFFFF_1234,
        tip: "Tip with ünïcode",
        state: NIS_HIDDEN,
        mask: NIS_HIDDEN,
        info: "Balloon body",
        version: 4,
        title: "Balloon title",
        info_flags: 0x24,
        guid: GUID_A,
        balloon_icon: Some(0xABCD),
    };
    let d = data(&p);
    assert_eq!(d.signature, SIGNATURE);
    assert_eq!(d.message, NIM_MODIFY);
    assert_eq!((d.hwnd, d.uid, d.flags), (0x0012_3456, 7, p.flags));
    assert_eq!((d.callback, d.hicon), (0x8001, 0xFFFF_1234));
    assert_eq!(d.tip, "Tip with ünïcode");
    assert_eq!((d.state, d.state_mask), (NIS_HIDDEN, NIS_HIDDEN));
    assert_eq!(d.info, "Balloon body");
    assert_eq!(d.version, 4);
    assert_eq!(d.info_title, "Balloon title");
    assert_eq!(d.info_flags, 0x24);
    assert_eq!(d.guid, GUID_A);
    assert_eq!(d.balloon_icon, Some(0xABCD));
}

#[test]
fn the_balloon_icon_is_read_only_when_the_payload_is_long_enough() {
    let d = data(&P { hwnd: 1, ..Default::default() });
    assert_eq!(d.balloon_icon, None);
}

#[test]
fn a_string_filling_its_whole_array_stops_at_the_array() {
    let mut b = bytes(&P { hwnd: 1, ..Default::default() });
    for i in 0..128 {
        put_str(&mut b, 8 + 24 + 2 * i, "x");
    }
    let d = parse_notify(&b).unwrap();
    assert_eq!(d.tip.chars().count(), 128);
}

#[test]
fn malformed_payloads_are_refused_and_never_panic() {
    assert!(parse_notify(&[]).is_none());
    assert!(parse_notify(&[0u8; 959]).is_none());
    assert!(parse_identifier(&[0u8; 39]).is_none());
    // Deterministic noise of every length up to past the full size.
    let mut seed = 0x1234_5678u32;
    for len in 0..1100 {
        let v: Vec<u8> = (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (seed >> 16) as u8
            })
            .collect();
        let _ = parse_notify(&v);
        let _ = parse_identifier(&v);
        let _ = without_info(&v);
    }
}

#[test]
fn the_copy_forwarded_to_explorer_has_nif_info_cleared_and_nothing_else_changed() {
    let p = P { hwnd: 9, flags: NIF_TIP | NIF_INFO, info: "x", tip: "t", ..Default::default() };
    let b = bytes(&p);
    let f = without_info(&b);
    assert_eq!(f.len(), b.len());
    let d = parse_notify(&f).unwrap();
    assert_eq!(d.flags, NIF_TIP);
    let mut expected = b.clone();
    put_u32(&mut expected, 20, NIF_TIP);
    assert_eq!(f, expected);
    // Too short to be ours: passed through untouched.
    assert_eq!(without_info(&[1, 2, 3]), vec![1, 2, 3]);
}

#[test]
fn the_icon_identifier_is_parsed_and_rect_replies_pack_two_halves() {
    let mut b = vec![0u8; 40];
    put_u32(&mut b, 0, 0x3475_3423);
    put_u32(&mut b, 4, 2);
    put_u32(&mut b, 8, 40);
    put_u32(&mut b, 16, 0x00AB_CDEF);
    put_u32(&mut b, 20, 3);
    b[24..40].copy_from_slice(&GUID_A);
    let id = parse_identifier(&b).unwrap();
    assert_eq!((id.message, id.hwnd, id.uid, id.guid), (2, 0x00AB_CDEF, 3, GUID_A));

    assert_eq!(rect_reply(1, 10, 20, 30, 40), Some(10 | (20 << 16)));
    assert_eq!(rect_reply(2, 10, 20, 30, 40), Some(30 | (40 << 16)));
    // A monitor left of the primary: negative x in a 16-bit half.
    assert_eq!(rect_reply(1, -5, 0, 0, 0), Some(0xFFFB));
    assert_eq!(rect_reply(7, 1, 2, 3, 4), None);
}

#[test]
fn callbacks_pack_by_version() {
    assert_eq!(pack(0, 5, 0x202, 100, 200), (5, 0x202));
    assert_eq!(pack(3, 5, 0x202, 100, 200), (5, 0x202));
    assert_eq!(pack(4, 5, 0x202, 100, 200), (100 | (200 << 16), 0x202 | (5 << 16)));
    // Negative coordinates and a wide id are truncated to 16-bit halves.
    assert_eq!(pack(4, 0x1_0005, 0x202, -1, 2), (0xFFFF | (2 << 16), 0x202 | (5 << 16)));
}

const LDOWN: isize = 0x201;
const LUP: isize = 0x202;
const LDBL: isize = 0x203;
const RDOWN: isize = 0x204;
const RUP: isize = 0x205;
const MDOWN: isize = 0x207;
const MUP: isize = 0x208;
const CTX: isize = 0x7B;
const SELECT: isize = 0x400;

fn events(v: &[(usize, isize)]) -> Vec<isize> {
    v.iter().map(|&(_, l)| l & 0xFFFF).collect()
}

#[test]
fn left_click_sequences() {
    assert_eq!(events(&click_events(0, 1, Button::Left, false, 0, 0)), [LDOWN, LUP]);
    assert_eq!(events(&click_events(3, 1, Button::Left, false, 0, 0)), [LDOWN, LUP, SELECT]);
    assert_eq!(events(&click_events(4, 1, Button::Left, true, 0, 0)), [LDBL, LUP, SELECT]);
    // v0/3 put the id in wParam.
    assert!(click_events(3, 9, Button::Left, false, 0, 0).iter().all(|&(w, _)| w == 9));
}

#[test]
fn right_and_middle_click_sequences() {
    assert_eq!(events(&click_events(0, 1, Button::Right, false, 0, 0)), [RDOWN, RUP]);
    let v4 = click_events(4, 2, Button::Right, false, 30, 40);
    assert_eq!(events(&v4), [RDOWN, RUP, CTX]);
    assert!(v4.iter().all(|&(w, l)| w == 30 | (40 << 16) && l >> 16 == 2));
    assert_eq!(events(&click_events(4, 1, Button::Middle, false, 0, 0)), [MDOWN, MUP]);
    assert_eq!(events(&click_events(4, 1, Button::Middle, true, 0, 0)), [0x209, MUP]);
}

#[test]
fn hover_sequences() {
    assert_eq!(events(&hover_events(3, 1, true, 0, 0)), [0x200, 0x2A1]);
    assert_eq!(events(&hover_events(4, 1, true, 0, 0)), [0x200, 0x2A1, 0x406]);
    assert_eq!(events(&hover_events(3, 1, false, 0, 0)), [0x2A3]);
    assert_eq!(events(&hover_events(4, 1, false, 0, 0)), [0x2A3, 0x407]);
}

fn add(hwnd: u32, uid: u32) -> P {
    P {
        message: NIM_ADD,
        hwnd,
        uid,
        flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        callback: 0x8000,
        hicon: 0x10,
        tip: "first",
        ..Default::default()
    }
}

#[test]
fn add_then_modify_merges_only_the_flagged_fields() {
    let mut s = Store::default();
    let a = s.apply(&data(&add(1, 1)));
    assert!(a.accepted && a.changed && a.icon);
    let key = a.key.unwrap();
    let m = s.apply(&data(&P {
        message: NIM_MODIFY,
        hwnd: 1,
        uid: 1,
        flags: NIF_TIP,
        tip: "second",
        hicon: 0x99, // not flagged: ignored
        ..Default::default()
    }));
    assert!(m.accepted && m.changed && !m.icon);
    assert_eq!(m.key, Some(key));
    let i = &s.icons[0];
    assert_eq!((i.tip.as_str(), i.hicon, i.callback), ("second", 0x10, 0x8000));
    // The same modify again changes nothing.
    let again = s.apply(&data(&P { message: NIM_MODIFY, hwnd: 1, uid: 1, flags: NIF_TIP, tip: "second", ..Default::default() }));
    assert!(again.accepted && !again.changed);
}

#[test]
fn add_without_a_window_is_refused_and_add_of_a_known_icon_updates_it() {
    let mut s = Store::default();
    assert!(!s.apply(&data(&add(0, 1))).accepted);
    assert!(s.icons.is_empty());
    let k = s.apply(&data(&add(1, 1))).key;
    let again = s.apply(&data(&P { tip: "renamed", ..add(1, 1) }));
    assert_eq!(again.key, k);
    assert_eq!(s.icons.len(), 1);
    assert_eq!(s.icons[0].tip, "renamed");
}

#[test]
fn modify_of_an_unknown_icon_adds_it_but_reports_failure() {
    let mut s = Store::default();
    let a = s.apply(&data(&P { message: NIM_MODIFY, ..add(4, 2) }));
    assert!(!a.accepted && a.changed);
    assert_eq!(s.icons.len(), 1);
}

#[test]
fn delete_and_setversion() {
    let mut s = Store::default();
    let k = s.apply(&data(&add(1, 1))).key;
    s.apply(&data(&add(1, 2)));
    let v = s.apply(&data(&P { message: NIM_SETVERSION, hwnd: 1, uid: 1, version: 4, ..Default::default() }));
    assert!(v.accepted);
    assert_eq!(s.icons[0].version, 4);
    let d = s.apply(&data(&P { message: NIM_DELETE, hwnd: 1, uid: 1, ..Default::default() }));
    assert!(d.accepted && d.changed && d.removed);
    assert_eq!(d.key, k);
    assert_eq!(s.icons.len(), 1);
    assert!(!s.apply(&data(&P { message: NIM_DELETE, hwnd: 1, uid: 1, ..Default::default() })).accepted);
    assert!(!s.apply(&data(&P { message: NIM_SETVERSION, hwnd: 7, uid: 7, ..Default::default() })).accepted);
}

#[test]
fn identity_is_window_and_id_or_an_equal_non_empty_guid() {
    let mut s = Store::default();
    let k = s.apply(&data(&P { flags: NIF_GUID | NIF_TIP, guid: GUID_A, ..add(1, 1) })).key;
    // Another window, another id, the same GUID: the same icon.
    let m = s.apply(&data(&P { message: NIM_MODIFY, hwnd: 2, uid: 9, flags: NIF_GUID | NIF_TIP, guid: GUID_A, tip: "g", ..Default::default() }));
    assert!(m.accepted);
    assert_eq!(m.key, k);
    assert_eq!(s.icons.len(), 1);
    // The callbacks now go to the window that spoke last.
    assert_eq!(s.find(2, 1, &[0; 16]).map(|i| i.key), k);
    assert_eq!(s.find(5, 5, &GUID_A).map(|i| i.key), k);
    // An empty GUID never matches by GUID.
    s.apply(&data(&add(3, 3)));
    assert!(s.find(4, 4, &[0; 16]).is_none());
}

#[test]
fn nis_hidden_honours_the_mask() {
    let mut s = Store::default();
    s.apply(&data(&add(1, 1)));
    s.apply(&data(&P { message: NIM_MODIFY, hwnd: 1, uid: 1, flags: NIF_STATE, state: NIS_HIDDEN, mask: 0, ..Default::default() }));
    assert!(!s.icons[0].hidden);
    s.apply(&data(&P { message: NIM_MODIFY, hwnd: 1, uid: 1, flags: NIF_STATE, state: NIS_HIDDEN, mask: NIS_HIDDEN, ..Default::default() }));
    assert!(s.icons[0].hidden);
    s.apply(&data(&P { message: NIM_MODIFY, hwnd: 1, uid: 1, flags: NIF_STATE, state: 0, mask: NIS_HIDDEN | NIS_SHAREDICON, ..Default::default() }));
    assert!(!s.icons[0].hidden);
}

#[test]
fn a_non_empty_info_is_a_balloon_and_an_empty_one_is_not() {
    let mut s = Store::default();
    let k = s.apply(&data(&add(1, 1))).key.unwrap();
    let b = s.apply(&data(&P { message: NIM_MODIFY, hwnd: 1, uid: 1, flags: NIF_INFO, info: "body", title: "head", info_flags: 2, ..Default::default() }));
    assert_eq!(b.balloon, Some(Balloon { key: k, title: "head".into(), text: "body".into(), flags: 2 }));
    let none = s.apply(&data(&P { message: NIM_MODIFY, hwnd: 1, uid: 1, flags: NIF_INFO, ..Default::default() }));
    assert_eq!(none.balloon, None);
    // Info text without the flag is not a balloon either.
    let unflagged = s.apply(&data(&P { message: NIM_MODIFY, hwnd: 1, uid: 1, flags: NIF_TIP, info: "x", ..Default::default() }));
    assert_eq!(unflagged.balloon, None);
}

#[test]
fn retain_drops_dead_windows_and_reports_their_keys() {
    let mut s = Store::default();
    let k1 = s.apply(&data(&add(1, 1))).key.unwrap();
    s.apply(&data(&add(2, 1)));
    let gone = s.retain(|hwnd| hwnd != 1);
    assert_eq!(gone, vec![k1]);
    assert_eq!(s.icons.len(), 1);
}

#[test]
fn explorers_work_area_is_the_monitor_minus_its_docked_taskbar() {
    let mon = (0, 0, 1920, 1080);
    // Bottom, top, left and right docks.
    assert_eq!(work_without(mon, (0, 1032, 1920, 1080)), (0, 0, 1920, 1032));
    assert_eq!(work_without(mon, (0, 0, 1920, 48)), (0, 48, 1920, 1080));
    assert_eq!(work_without(mon, (0, 0, 60, 1080)), (60, 0, 1920, 1080));
    assert_eq!(work_without(mon, (1860, 0, 1920, 1080)), (0, 0, 1860, 1080));
    // An auto-hidden bar sticks out of the monitor and reserves nothing.
    assert_eq!(work_without(mon, (0, 1078, 1920, 1126)), mon);
    // A bar of another monitor reserves nothing here.
    assert_eq!(work_without(mon, (1920, 1032, 3840, 1080)), mon);
    // A monitor left of the primary.
    assert_eq!(work_without((-1280, 0, 0, 1024), (-1280, 976, 0, 1024)), (-1280, 0, 0, 976));
}
