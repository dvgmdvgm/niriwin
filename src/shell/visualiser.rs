//! **The Media tab's live visualiser** (`.scratch/caelestia-shell/spec.md`, story 51): what the
//! default output is playing, captured through WASAPI loopback on a thread of its own while
//! [`start`]ed, turned into bars by [`crate::model::spectrum`].
//!
//! The caller paces the repaint and reads [`bars`] each frame; `wake` is called only when
//! sound starts after silence, so a drawer at rest can begin animating.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::model::spectrum::Spectrum;

/// Samples per analysis block: 43 ms at 48 kHz.
const SIZE: usize = 2048;
const TICK: Duration = Duration::from_millis(10);
/// The same while nothing sounds and every bar is down: soon enough for a sound's first beat.
const QUIET_TICK: Duration = Duration::from_millis(40);

static BARS: Mutex<Vec<f32>> = Mutex::new(Vec::new());
static RUNNING: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

/// Starts capturing into `bars` bars (60 is caelestia's); a second start restarts.
pub fn start(bars: usize, wake: fn()) {
    stop();
    *lock(&BARS) = vec![0.0; bars];
    let stop = Arc::new(AtomicBool::new(false));
    *lock(&RUNNING) = Some(stop.clone());
    let _ = std::thread::Builder::new().name("visualiser".into()).spawn(move || {
        crate::shell::sources::thread_init();
        crate::shell::quiet_thread();
        while !stop.load(Ordering::Relaxed) {
            // Returns on any capture error (the device went away, the default changed and the
            // old one was invalidated): open the default again after a breath.
            capture(bars, wake, &stop);
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// Stops capturing; the bars fall to zero.
pub fn stop() {
    if let Some(s) = lock(&RUNNING).take() {
        s.store(true, Ordering::Relaxed);
    }
    lock(&BARS).iter_mut().for_each(|b| *b = 0.0);
}

/// Whether the sound is being captured.
pub fn listening() -> bool {
    lock(&RUNNING).is_some()
}

/// The bars as they stand, 0..1 each; empty before the first [`start`].
pub fn bars() -> Vec<f32> {
    lock(&BARS).clone()
}

fn capture(bars: usize, wake: fn(), stop: &AtomicBool) -> Option<()> {
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = e.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).ok()?;
        let fmt = client.GetMixFormat().ok()?;
        let f = *fmt;
        // The SubFormat GUID's first field sits 24 bytes in (WAVEFORMATEXTENSIBLE is packed).
        let sub = (f.wFormatTag == 0xFFFE).then(|| std::ptr::read_unaligned((fmt as *const u8).add(24) as *const u32));
        let float = f.wFormatTag == 3 || sub == Some(3);
        let int16 = (f.wFormatTag == 1 || sub == Some(1)) && f.wBitsPerSample == 16;
        let (channels, rate) = (f.nChannels.max(1) as usize, f.nSamplesPerSec);
        let ok = (float && f.wBitsPerSample == 32 || int16)
            && client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 1_000_000, 0, fmt, None).is_ok();
        CoTaskMemFree(Some(fmt as *const _));
        if !ok {
            return None;
        }
        let cap: IAudioCaptureClient = client.GetService().ok()?;
        client.Start().ok()?;
        let mut spectrum = Spectrum::new(bars, SIZE, rate);
        let mut ring: VecDeque<f32> = std::iter::repeat_n(0.0, SIZE).collect();
        let quiet_tick = (rate as usize / 100).max(1);
        let mut out = Some(());
        let mut quiet = false;
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(if quiet { QUIET_TICK } else { TICK });
            let mut got = 0;
            loop {
                let Ok(n) = cap.GetNextPacketSize() else {
                    out = None;
                    break;
                };
                if n == 0 {
                    break;
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                if cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None).is_err() {
                    out = None;
                    break;
                }
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null();
                for i in 0..frames as usize {
                    let mut sum = 0.0;
                    if !silent {
                        for c in 0..channels {
                            let k = i * channels + c;
                            sum += if float { *(data as *const f32).add(k) } else { *(data as *const i16).add(k) as f32 / 32768.0 };
                        }
                    }
                    ring.push_back(sum / channels as f32);
                }
                got += frames as usize;
                let _ = cap.ReleaseBuffer(frames);
            }
            if out.is_none() {
                break;
            }
            // Loopback sends nothing while nothing plays: count that as silence, so the bars fall.
            if got == 0 {
                ring.extend(std::iter::repeat_n(0.0, quiet_tick));
            }
            while ring.len() > SIZE {
                ring.pop_front();
            }
            // Silence through and through, and the bars already down: there is nothing to work out.
            quiet = spectrum.bars().iter().all(|b| *b == 0.0) && ring.iter().all(|x| *x == 0.0);
            if quiet {
                continue;
            }
            let new = spectrum.feed(ring.make_contiguous()).to_vec();
            let started = {
                let mut b = lock(&BARS);
                // `stop` zeroes the bars under this same lock; a stopped thread leaves them be.
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let was_quiet = b.iter().all(|v| *v == 0.0);
                let started = was_quiet && new.iter().any(|v| *v > 0.0);
                *b = new;
                started
            };
            if started {
                wake();
            }
        }
        let _ = client.Stop();
        out
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
