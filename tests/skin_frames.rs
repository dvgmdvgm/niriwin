//! **The skins on the card** (ADR 0019): the two passes on a real window's swap chain and in memory -
//! that the device takes every shader, that a frame at rest is the same frame, that what a skin
//! paints stays inside the rectangles it says it painted, and that the matter is there at all.
//! Needs a hardware Direct3D device, as the program does.

use niriwin::model::config::Config;
use niriwin::model::drawers::{Kind, Why};
use niriwin::model::ids::MonitorId;
use niriwin::model::skin::Skin;
use niriwin::shell::frame::{self, Mon};
use niriwin::shell::gpu::{Gpu, Kind as Surface};
use niriwin::shell::{bar, overlay};

use crate::PROGRAM as ONE;

const W: i32 = 900;
const H: i32 = 600;

fn gpu() -> Gpu {
    niriwin::shell::icon_font::resolve().expect("an icon font");
    Gpu::create(&std::env::temp_dir()).expect("a hardware Direct3D device")
}

/// A monitor of its own, dressed in `skin`, nothing on it but the bars.
fn dress(skin: Skin, monitor: MonitorId) {
    let cfg = Config::parse(&format!("[shell]\nskin = \"{}\"\ndashboard = true\n[shell.bottom]\nstate = \"rim\"\n", skin.word()));
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    bar::configure(&cfg);
    let mut st = frame::state();
    st.settings = frame::Settings { skin, shell: cfg.shell_settings(), ..Default::default() };
    st.mons.clear();
    let mut m = Mon::offscreen(monitor, W, H, 1.0);
    m.drawers.apply_shell(&st.settings.shell);
    m.drawers.motions = skin.drawers();
    st.mons.push(m);
}

/// The program's state as the next test expects it.
fn undress() {
    bar::configure(&Config::default());
    let mut st = frame::state();
    st.settings = frame::Settings::default();
    st.mons.clear();
}

fn alpha(px: &[u8], x: i32, y: i32) -> u8 {
    px[((y * W + x) * 4 + 3) as usize]
}

#[test]
fn each_skin_makes_its_band_and_leaves_the_desktop_alone() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for skin in [Skin::Glass] {
        let id = MonitorId(77_100 + skin as u64);
        dress(skin, id);
        let px = frame::skin_offscreen(&gpu, id, 10_000.0).expect("a frame");
        let widest = (0..W).filter(|x| alpha(&px, *x, 16) > 200).count();
        assert!(widest > 60, "{skin:?}: the capsules ({widest} px)");
        assert_eq!(alpha(&px, W / 2, H / 2), 0, "{skin:?}: the desktop shows through whole");
        // Premultiplied: no channel is brighter than its alpha, or the desktop would glow.
        let over = px.chunks_exact(4).filter(|p| p[..3].iter().any(|c| *c > p[3].saturating_add(1))).count();
        assert_eq!(over, 0, "{skin:?}: pixels brighter than their alpha");
        let again = frame::skin_offscreen(&gpu, id, 10_000.0).expect("a frame");
        assert!(px == again, "{skin:?}: a skin at rest is one picture");
        assert!(!frame::state().mons[0].life.moving(10_000.0), "{skin:?} rests");
    }
    undress();
}

#[test]
fn a_drawer_comes_out_whole_and_is_gone_when_closed() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for skin in [Skin::Glass] {
        let id = MonitorId(77_200 + skin as u64);
        dress(skin, id);
        let t = 50_000.0;
        frame::state().mons[0].drawers.open(Kind::Dashboard, Why::Asked { visited: false }, t);
        for at in [1.0, 150.0, 400.0] {
            frame::skin_offscreen(&gpu, id, t + at).expect("a frame on the way");
        }
        let px = frame::skin_offscreen(&gpu, id, t + 5000.0).expect("a frame");
        assert!(alpha(&px, W / 2, 200) > 230, "{skin:?}: the drawer stands");
        frame::state().mons[0].drawers.close(Kind::Dashboard, t + 6000.0);
        frame::skin_offscreen(&gpu, id, t + 6200.0).expect("a frame on the way back");
        let px = frame::skin_offscreen(&gpu, id, t + 9000.0).expect("a frame");
        assert_eq!(alpha(&px, W / 2, 200), 0, "{skin:?}: nothing is left of it");
    }
    undress();
}

/// The glass is seen through, and white ink reads on it over anything: over a white screen it is held at
/// grey, over a blue one it is blue.
#[test]
fn glass_shows_what_is_under_it_and_stays_dark_enough_to_read_on() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let over = |n: u64, screen: &dyn Fn(i32) -> [u8; 3]| {
        niriwin::shell::skin::fix_screen(Some(std::sync::Arc::new((0..H).flat_map(|_| 0..W).flat_map(|x| { let c = screen(x); [c[0], c[1], c[2], 255] }).collect())));
        let id = MonitorId(77_500 + n);
        dress(Skin::Glass, id);
        frame::state().mons[0].drawers.open(Kind::Dashboard, Why::Asked { visited: false }, 50_000.0);
        frame::skin_offscreen(&gpu, id, 50_001.0).expect("a frame on the way");
        let px = frame::skin_offscreen(&gpu, id, 60_000.0).expect("a frame");
        let body = frame::state().mons[0].outs[0].body();
        // Between the body's lower edge and its first card: glass and nothing else.
        let at = move |x: f32, up: f32| { let i = (((body.b - up) as i32 * W + x as i32) * 4) as usize; [px[i], px[i + 1], px[i + 2]] };
        (at, (body.l + body.r) / 2.0)
    };
    let (white, mid) = over(0, &|_| [255; 3]);
    let c = white(mid, 9.0);
    assert!(c.iter().all(|v| (30..120).contains(v)), "a white window under it: {c:?}");
    let (blue, mid) = over(1, &|_| [220, 40, 20]);
    let c = blue(mid, 9.0);
    assert!(c[0] > c[2] + 40, "a blue one: {c:?}");
    // Two halves: well inside each the glass has its colour.
    let (halves, mid) = over(2, &|x| if x < W / 2 { [220, 40, 20] } else { [20, 40, 220] });
    let (l, r) = (halves(mid - 120.0, 9.0), halves(mid + 120.0, 9.0));
    assert!(l[0] > l[2] + 30 && r[2] > r[0] + 30, "{l:?} {r:?}");
    niriwin::shell::skin::fix_screen(None);
    undress();
}

/// The focus ring is a tube of glass round the window: nothing of it on the window or far from it, whole
/// where the pictures over its window are not, square round a square window, lit, and at rest one picture.
#[test]
fn the_focus_ring_is_glass_round_the_window_and_nowhere_else() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let id = MonitorId(77_600);
    let hole = niriwin::model::frame::Box2::new(200.0, 100.0, 700.0, 500.0);
    let tube = |radius: f32, came: f32| niriwin::shell::skin::Tube { hole, radius, t: 4.0, lap: 1.0, rgb: 0xE0_A0_20, came, a: 1.0, at: (0, 0), screen: (W as u32, H as u32), scale: 1.0, wall: true };
    let make = |q: &niriwin::shell::skin::Tube, covers: &[niriwin::model::frame::Box2]| niriwin::shell::skin::ring_offscreen(&gpu, id, (W, H), q, covers).expect("a ring");
    let px = make(&tube(8.0, 1.0), &[]);
    assert!([(450, 97), (450, 503), (197, 300), (703, 300)].iter().all(|(x, y)| alpha(&px, *x, *y) > 250), "it stands on all four sides");
    assert!([(450, 300), (204, 300), (450, 104), (450, 80), (180, 300), (880, 580)].iter().all(|(x, y)| alpha(&px, *x, *y) == 0), "and nowhere else");
    assert!(!px.chunks_exact(4).any(|p| p[..3].iter().any(|c| *c > p[3].saturating_add(1))), "no pixel is brighter than its alpha");
    let at = |px: &[u8], x: i32, y: i32| { let i = ((y * W + x) * 4) as usize; (px[i] as i32, px[i + 1] as i32, px[i + 2] as i32) };
    assert!((95..100).any(|y| { let c = at(&px, 450, y); c.2 > c.0 + 40 }), "it has its colour");
    assert!((94..101).map(|y| at(&px, 230, y).0).max() > (94..101).map(|y| at(&px, 230, y).0).min().map(|m| m + 60), "and a light along it");
    assert!(px == make(&tube(8.0, 1.0), &[]), "at rest it is one picture");
    assert!(px != make(&tube(8.0, 0.4), &[]), "the light comes round with the focus");
    // The outer corner: there round a square window, cut off round a round one.
    assert!(alpha(&make(&tube(0.0, 1.0), &[]), 195, 95) > 250 && alpha(&px, 195, 95) < 200);
    let cut = make(&tube(8.0, 1.0), &[niriwin::model::frame::Box2::new(400.0, 50.0, 500.0, 200.0)]);
    assert!(alpha(&cut, 450, 97) == 0 && alpha(&cut, 390, 97) > 250, "what is drawn over the window hides its ring");
    undress();
}

#[test]
fn a_real_windows_swap_chain_takes_the_skinned_frames() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    unsafe extern "system" fn plain(h: windows::Win32::Foundation::HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
        unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, m, w, l) }
    }
    let hwnd = overlay::open(
        windows::core::w!("NiriWinSkinTest"),
        windows::core::w!("NiriWin skin test"),
        Some(plain),
        overlay::Brush::None,
        overlay::EX_CLICK_THROUGH | windows::Win32::UI::WindowsAndMessaging::WS_EX_NOREDIRECTIONBITMAP,
        (0, 0, W, H),
    )
    .expect("a window");
    let surface = gpu.surface(Surface::Frame, hwnd, W, H).expect("a surface");
    // One chain through every skin and back to the plain shell, as a live switch does it.
    for (n, skin) in [Skin::Amber, Skin::Glass, Skin::Amber].into_iter().enumerate() {
        let id = MonitorId(77_300 + n as u64);
        dress(skin, id);
        frame::set_hosting(true);
        let now = frame::now_ms();
        frame::state().mons[0].life.birth(now);
        frame::state().mons[0].drawers.open(Kind::Dashboard, Why::Asked { visited: false }, now);
        for i in 0..12 {
            if i == 6 {
                frame::state().mons[0].drawers.close(Kind::Dashboard, frame::now_ms());
            }
            assert_eq!(frame::paint(&gpu, &surface, None, id), Ok(()), "{skin:?}, frame {i}");
        }
        // The monitor changed its mode: the chain is made again under the skin.
        surface.resize(W - 100 * (n as i32 % 2), H).expect("nothing holds the old buffers");
        frame::state().mons[0].w = W - 100 * (n as i32 % 2);
        for _ in 0..3 {
            assert_eq!(frame::paint(&gpu, &surface, None, id), Ok(()), "{skin:?} after a resize");
        }
    }
    undress();
    drop(surface);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
    }
}

/// A pass where only the matter moves keeps the writing; a paint asked for by a command never does.
#[test]
fn a_widget_that_changed_is_written_even_after_a_pass_of_the_matter_alone() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let id = MonitorId(77_400);
    dress(Skin::Glass, id);
    frame::set_hosting(true);
    niriwin::shell::widgets::preset::fix_clock("11:11");
    let now = frame::now_ms();
    let first = frame::skin_offscreen(&gpu, id, now).expect("a frame");
    // The matter alone moves and settles; then the clock ticks, as a `BarPaint` command brings it.
    frame::state().mons[0].dirty = false;
    frame::state().mons[0].life.birth(frame::now_ms());
    assert_eq!(frame::step(false), vec![id], "what moves wakes the pass");
    frame::skin_offscreen(&gpu, id, now).expect("the matter alone");
    frame::state().mons[0].life = Default::default();
    assert!(frame::step(false).is_empty(), "at rest nothing is painted");
    niriwin::shell::widgets::preset::fix_clock("20:48");
    let after = frame::skin_offscreen(&gpu, id, now).expect("a frame");
    assert!(first != after, "the new time is on the glass");
    niriwin::shell::widgets::preset::fix_clock("14:32");
    undress();
}

/// What moves behind a panel moves in its glass: a window's new picture is a pass of the glass alone, the
/// writing on it untouched; the window gone, the wallpaper is there and not the last picture of it.
#[test]
fn the_glass_of_a_panel_shows_what_moves_behind_it() {
    use niriwin::shell::behind::{fix, Pane};
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let id = MonitorId(77_700);
    niriwin::shell::skin::fix_screen(Some(std::sync::Arc::new([128, 128, 128, 255].repeat((W * H) as usize))));
    dress(Skin::Glass, id);
    frame::set_hosting(true);
    let window = |bgr: [u8; 3]| {
        let px = [bgr[0], bgr[1], bgr[2], 255].repeat((W * H) as usize);
        let desc = D3D11_TEXTURE2D_DESC { Width: W as u32, Height: H as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, ..Default::default() };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: px.as_ptr().cast(), SysMemPitch: W as u32 * 4, SysMemSlicePitch: 0 };
        let mut t = None;
        unsafe { gpu.device().CreateTexture2D(&desc, Some(&data), Some(&mut t)) }.expect("a texture");
        t.expect("a texture")
    };
    let now = frame::now_ms();
    frame::state().mons[0].drawers.open(Kind::Dashboard, Why::Asked { visited: false }, now - 9000.0);
    fix(Some(vec![]));
    let shot = || {
        let px = frame::skin_offscreen(&gpu, id, frame::now_ms()).expect("a frame");
        let b = frame::state().mons[0].outs[0].body();
        let i = (((b.b - 9.0) as i32 * W + ((b.l + b.r) / 2.0) as i32) * 4) as usize;
        [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
    };
    let grey = shot();
    assert!((grey[0] - grey[2]).abs() < 12, "the screen as it was taken: {grey:?}");
    frame::state().mons[0].dirty = false;
    let settle = || {
        let t = std::time::Instant::now();
        while !frame::step(false).is_empty() && t.elapsed().as_secs() < 5 {
            shot();
            frame::state().mons[0].dirty = false;
        }
    };
    settle();
    let mut seen = Vec::new();
    for bgr in [[230, 30, 20], [20, 30, 230]] {
        std::thread::sleep(std::time::Duration::from_millis(20));
        fix(Some(vec![Pane::of(7, window(bgr), (0.0, 0.0), 1.0)]));
        frame::behind_moved(id);
        assert_eq!(frame::step(false), vec![id], "a picture that came is a frame");
        assert_eq!(frame::state().mons[0].still, (false, true), "of the glass over the windows, not of the empty desk's");
        seen.push(shot());
        frame::state().mons[0].dirty = false;
        assert!(frame::step(false).is_empty(), "and one frame");
    }
    assert!(seen[0][0] > seen[0][2] + 30, "blue behind it: {:?}", seen[0]);
    assert!(seen[1][2] > seen[1][0] + 30, "red behind it: {:?}", seen[1]);
    // The window went: nothing red is left of it.
    std::thread::sleep(std::time::Duration::from_millis(20));
    fix(Some(vec![]));
    frame::behind_moved(id);
    frame::step(false);
    let c = shot();
    assert!(c[2] < seen[1][2] - 25, "its last picture stands: {c:?} after {:?}", seen[1]);
    fix(None);
    niriwin::shell::skin::fix_screen(None);
    frame::set_hosting(false);
    undress();
}
