//! **The playing track's cover and its player's name** (the Frame shell's media cards,
//! ADR 0009): the media session's thumbnail (SMTC), decoded by WIC into premultiplied BGRA,
//! fetched again only when the track changes, on a worker of its own. Also a picture file
//! decoded the same way (a chosen avatar).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::{Interface, HSTRING};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, IStream, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};

pub type Pixels = (u32, u32, Arc<Vec<u8>>);

struct Art {
    key: String,
    cover: Option<Pixels>,
    player: Option<String>,
}

static ART: Mutex<Option<Art>> = Mutex::new(None);
static RUNNING: AtomicBool = AtomicBool::new(false);
static WANTED: AtomicBool = AtomicBool::new(false);

fn lock() -> std::sync::MutexGuard<'static, Option<Art>> {
    ART.lock().unwrap_or_else(|e| e.into_inner())
}

/// Start or stop following the media session.
pub fn want(on: bool) {
    WANTED.store(on, Ordering::Relaxed);
    if on && !RUNNING.swap(true, Ordering::Relaxed) {
        let _ = std::thread::Builder::new().name("media-art".into()).spawn(worker);
    }
}

pub fn cover() -> Option<Pixels> {
    lock().as_ref().and_then(|a| a.cover.clone())
}

/// The player's name ("Spotify"), from its app id.
pub fn player() -> Option<String> {
    lock().as_ref().and_then(|a| a.player.clone())
}

fn worker() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
    let mut manager = None;
    while WANTED.load(Ordering::Relaxed) {
        // Asked again until it answers: the media session service may be started later.
        if manager.is_none() {
            manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
        }
        if let Some(m) = &manager {
            let (key, player, session) = match m.GetCurrentSession() {
                Ok(s) => {
                    let props = s.TryGetMediaPropertiesAsync().and_then(|op| op.join()).ok();
                    let title = props.as_ref().and_then(|p| p.Title().ok()).map(|h| h.to_string()).unwrap_or_default();
                    let artist = props.as_ref().and_then(|p| p.Artist().ok()).map(|h| h.to_string()).unwrap_or_default();
                    let app = s.SourceAppUserModelId().map(|h| h.to_string()).unwrap_or_default();
                    (format!("{app}\u{1}{title}\u{1}{artist}"), Some(app_name(&app)), Some((s, props)))
                }
                Err(_) => (String::new(), None, None),
            };
            let known = lock().as_ref().map(|a| a.key.clone());
            if known.as_deref() != Some(key.as_str()) {
                let cover = session.and_then(|(_, props)| {
                    let thumb = props?.Thumbnail().ok()?;
                    let stream = thumb.OpenReadAsync().ok()?.join().ok()?;
                    let istream: IStream = unsafe { windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream(&stream) }.ok()?;
                    decode_stream(&istream, 256)
                });
                *lock() = Some(Art { key, cover, player: player.filter(|p| !p.is_empty()) });
                crate::shell::frame::data_changed();
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
    RUNNING.store(false, Ordering::Relaxed);
}

/// "Spotify.exe" -> "Spotify"; "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify" -> "Spotify";
/// "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic" -> "ZuneMusic".
pub fn app_name(id: &str) -> String {
    let tail = id.rsplit('!').next().unwrap_or(id);
    let tail = tail.trim_end_matches(".exe").trim_end_matches(".EXE");
    let tail = tail.rsplit(['\\', '/']).next().unwrap_or(tail);
    let tail = tail.rsplit('.').next().unwrap_or(tail);
    let mut c = tail.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

fn factory() -> Option<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.ok()
}

fn convert(wic: &IWICImagingFactory, source: &IWICBitmapSource, max: u32) -> Option<Pixels> {
    unsafe {
        let (mut w, mut h) = (0u32, 0u32);
        source.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 {
            return None;
        }
        let k = (max as f32 / w.max(h) as f32).min(1.0);
        let (tw, th) = (((w as f32) * k).round().max(1.0) as u32, ((h as f32) * k).round().max(1.0) as u32);
        let scaler = wic.CreateBitmapScaler().ok()?;
        scaler.Initialize(source, tw, th, WICBitmapInterpolationModeFant).ok()?;
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let mut bytes = vec![0u8; (tw * th * 4) as usize];
        conv.CopyPixels(std::ptr::null(), tw * 4, &mut bytes).ok()?;
        Some((tw, th, Arc::new(bytes)))
    }
}

fn decode_stream(stream: &IStream, max: u32) -> Option<Pixels> {
    let wic = factory()?;
    unsafe {
        let decoder = wic.CreateDecoderFromStream(stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        convert(&wic, &frame.cast().ok()?, max)
    }
}

/// A picture file at full size (offscreen shots draw a wallpaper under the frame).
pub fn picture_full(path: &str) -> Option<Pixels> {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let wic = factory()?;
    unsafe {
        let decoder = wic
            .CreateDecoderFromFilename(&HSTRING::from(path), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        convert(&wic, &frame.cast().ok()?, 16384)
    }
}

/// A picture file, decoded once and kept (the avatar).
pub fn picture_file(path: &str) -> Option<Pixels> {
    static CACHE: Mutex<Option<(String, Option<Pixels>)>> = Mutex::new(None);
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((p, px)) = c.as_ref() {
        if p == path {
            return px.clone();
        }
    }
    let px = (|| {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let wic = factory()?;
        unsafe {
            let decoder = wic
                .CreateDecoderFromFilename(&HSTRING::from(path), None, windows::Win32::Foundation::GENERIC_READ, WICDecodeMetadataCacheOnDemand)
                .ok()?;
            let frame = decoder.GetFrame(0).ok()?;
            convert(&wic, &frame.cast().ok()?, 256)
        }
    })();
    *c = Some((path.to_string(), px.clone()));
    px
}
