//! **The frame's system data, the pure parts** (`.scratch/caelestia-shell/spec.md`, "Data"):
//! wttr.in's j1 reply, the uptime line, the visualiser's spectrum, and the small maps the
//! collector reads Windows' answers through.

use niriwin::model::spectrum::{fft, Spectrum};
use niriwin::model::weather::{icon, parse, uptime};
use niriwin::shell::sysinfo::{embedded_images, gpu_usage, os_name, power_mode_of, PowerMode};

/// wttr.in's `?format=j1` shape, written by hand from its documented reply (every value a
/// string, every text a `[{"value": ...}]`), trimmed to what the card reads plus some noise.
const SAMPLE: &str = r#"{
  "current_condition": [{
    "FeelsLikeC": "5", "FeelsLikeF": "41", "cloudcover": "75", "humidity": "87",
    "localObsDateTime": "2026-11-17 10:23 AM", "observation_time": "09:23 AM",
    "precipMM": "0.0", "pressure": "1012", "temp_C": "7", "temp_F": "45", "uvIndex": "1",
    "visibility": "10", "weatherCode": "116",
    "weatherDesc": [{"value": "Partly cloudy "}],
    "weatherIconUrl": [{"value": ""}],
    "winddir16Point": "SW", "winddirDegree": "230", "windspeedKmph": "15", "windspeedMiles": "9"
  }],
  "nearest_area": [{
    "areaName": [{"value": "Valencia"}], "country": [{"value": "Spain"}],
    "latitude": "39.470", "longitude": "-0.377", "population": "0",
    "region": [{"value": "Valencia"}], "weatherUrl": [{"value": ""}]
  }],
  "request": [{"query": "Lat 39.47 and Lon -0.38", "type": "LatLon"}],
  "weather": [{
    "astronomy": [{"moon_illumination": "12", "moon_phase": "Waxing Crescent",
                   "moonrise": "11:02 AM", "moonset": "08:14 PM",
                   "sunrise": "07:41 AM", "sunset": "05:46 PM"}],
    "avgtempC": "10", "avgtempF": "50", "date": "2026-11-17",
    "hourly": [{"time": "0", "tempC": "6", "weatherDesc": [{"value": "Clear \"night\""}], "chanceofrain": "0"}],
    "maxtempC": "14", "maxtempF": "57", "mintempC": "6", "mintempF": "43",
    "sunHour": "8.7", "totalSnow_cm": "0.0", "uvIndex": "2"
  }]
}"#;

#[test]
fn a_j1_reply_reads_into_the_card() {
    let w = parse(SAMPLE).expect("the sample parses");
    assert_eq!(w.temp_c, 7.0);
    assert_eq!(w.feels_c, 5.0);
    assert_eq!(w.condition, "Partly cloudy");
    assert_eq!(w.code, 116);
    assert_eq!(w.icon, "partly_cloudy_day");
    assert_eq!(w.humidity, 87);
    assert_eq!(w.wind_kmh, 15.0);
    assert_eq!(w.wind_dir, "SW");
    assert_eq!((w.high_c, w.low_c), (14.0, 6.0));
    assert_eq!(w.area, "Valencia");
}

#[test]
fn after_sunset_the_icon_is_the_night_one() {
    let late = SAMPLE.replace("2026-11-17 10:23 AM", "2026-11-17 07:05 PM");
    assert_eq!(parse(&late).unwrap().icon, "partly_cloudy_night");
    let early = SAMPLE.replace("2026-11-17 10:23 AM", "2026-11-17 06:59 AM").replace("\"116\"", "\"113\"");
    assert_eq!(parse(&early).unwrap().icon, "clear_night");
}

#[test]
fn a_broken_reply_is_no_weather_not_a_panic() {
    for bad in ["", "{", "[]", "null", "{\"current_condition\": []}", "Unknown location; please try ~", &SAMPLE[..SAMPLE.len() / 2]] {
        assert!(parse(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn weather_codes_map_to_material_symbols() {
    assert_eq!(icon(113, true), "clear_day");
    assert_eq!(icon(113, false), "clear_night");
    assert_eq!(icon(116, true), "partly_cloudy_day");
    assert_eq!(icon(119, true), "cloud");
    assert_eq!(icon(122, false), "cloud");
    assert_eq!(icon(143, true), "foggy");
    assert_eq!(icon(248, true), "foggy");
    assert_eq!(icon(296, true), "rainy");
    assert_eq!(icon(353, true), "rainy");
    assert_eq!(icon(200, true), "thunderstorm");
    assert_eq!(icon(389, true), "thunderstorm");
    assert_eq!(icon(338, true), "weather_snowy");
    assert_eq!(icon(227, true), "weather_snowy");
    assert_eq!(icon(9999, true), "cloud");
}

#[test]
fn uptime_reads_like_caelestia() {
    assert_eq!(uptime(0), "up 0 minutes");
    assert_eq!(uptime(61), "up 1 minute");
    assert_eq!(uptime(3600 + 23 * 60 + 5), "up 1 hour, 23 minutes");
    assert_eq!(uptime(2 * 3600), "up 2 hours");
    assert_eq!(uptime(2 * 86400 + 3 * 3600 + 59 * 60), "up 2 days, 3 hours");
    assert_eq!(uptime(86400 + 60), "up 1 day");
}

#[test]
fn the_fft_finds_a_cosine_in_its_bin() {
    let n = 64;
    let mut re: Vec<f32> = (0..n).map(|i| (2.0 * std::f32::consts::PI * 5.0 * i as f32 / n as f32).cos()).collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    let mag: Vec<f32> = re.iter().zip(&im).map(|(r, i)| (r * r + i * i).sqrt()).collect();
    assert!((mag[5] - n as f32 / 2.0).abs() < 1e-3, "{}", mag[5]);
    assert!((mag[n - 5] - n as f32 / 2.0).abs() < 1e-3);
    assert!(mag.iter().enumerate().filter(|(k, _)| *k != 5 && *k != n - 5).all(|(_, m)| *m < 1e-3));
}

fn sine(freq: f32, rate: u32, n: usize, amp: f32) -> Vec<f32> {
    (0..n).map(|i| amp * (2.0 * std::f32::consts::PI * freq * i as f32 / rate as f32).sin()).collect()
}

#[test]
fn a_pure_sine_lands_in_its_bar() {
    let s = Spectrum::new(60, 2048, 48000);
    for (freq, bar) in [(1000.0, 32), (100.0, 9), (8000.0, 53)] {
        let levels = s.levels(&sine(freq, 48000, 2048, 0.5));
        let loudest = levels.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        // log-spaced 40 Hz - 16 kHz: bar = floor(60 * ln(f / 40) / ln(400))
        assert_eq!(loudest, bar, "{freq} Hz: {levels:?}");
        assert!(levels[bar] > 0.5 && levels[bar] <= 1.0, "{freq} Hz is loud: {}", levels[bar]);
        // Below ~250 Hz a bar is narrower than a 2048-point Hann main lobe (±47 Hz), so a bass
        // tone lights its neighbours too; above it a tone stays within its own few bars.
        if freq > 250.0 {
            assert!(levels.iter().enumerate().filter(|(i, _)| i.abs_diff(bar) > 3).all(|(_, l)| *l < 0.25), "{freq} Hz stays put");
        }
    }
}

#[test]
fn silence_is_all_zeros_and_bars_fall_after_a_sound() {
    let mut s = Spectrum::new(60, 2048, 48000);
    assert_eq!(s.feed(&vec![0.0; 2048]), vec![0.0; 60].as_slice());
    let tone = sine(1000.0, 48000, 2048, 0.5);
    let up = s.feed(&tone)[32];
    let up2 = s.feed(&tone)[32];
    assert!(up > 0.0 && up2 >= up, "attack rises: {up} {up2}");
    let mut last = up2;
    for _ in 0..200 {
        let now = s.feed(&vec![0.0; 2048])[32];
        assert!(now <= last);
        last = now;
    }
    assert_eq!(last, 0.0, "decays to nothing");
}

#[test]
fn gpu_usage_sums_each_engine_type_and_takes_the_busiest() {
    let samples = [
        ("pid_1_luid_0x0_0xD_phys_0_eng_0_engtype_3D".to_string(), 20.0),
        ("pid_2_luid_0x0_0xD_phys_0_eng_0_engtype_3D".to_string(), 15.0),
        ("pid_2_luid_0x0_0xD_phys_0_eng_3_engtype_VideoDecode".to_string(), 30.0),
        ("pid_3_luid_0x0_0xD_phys_0_eng_5_engtype_Copy".to_string(), 1.0),
    ];
    assert_eq!(gpu_usage(&samples), 35.0);
    assert_eq!(gpu_usage(&[]), 0.0);
    assert_eq!(gpu_usage(&[("pid_1_engtype_3D".into(), 70.0), ("pid_2_engtype_3D".into(), 60.0)]), 100.0);
}

#[test]
fn the_os_name_comes_from_the_build_and_the_product_type() {
    assert_eq!(os_name(26200, 0x30), "Windows 11 Pro");
    assert_eq!(os_name(22631, 0x65), "Windows 11 Home");
    assert_eq!(os_name(19045, 0x04), "Windows 10 Enterprise");
    assert_eq!(os_name(26100, 0x79), "Windows 11 Education");
    assert_eq!(os_name(26100, 0xA1), "Windows 11 Pro for Workstations");
    assert_eq!(os_name(26100, 0xDEAD), "Windows 11");
}

#[test]
fn overlay_guids_are_power_modes() {
    assert_eq!(power_mode_of(0), PowerMode::Balanced);
    assert_eq!(power_mode_of(0x3af9b8d9_7c97_431d_ad78_34a8bfea439f), PowerMode::Balanced);
    assert_eq!(power_mode_of(0x961cc777_2547_4f9d_8174_7d86181b8a7a), PowerMode::Saver);
    assert_eq!(power_mode_of(0xded574b5_45a0_4f42_8737_46345c09c238), PowerMode::Performance);
    assert_eq!(power_mode_of(0x1234), PowerMode::Balanced);
}

#[test]
fn an_accountpicture_ms_file_holds_its_images_largest_last() {
    let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 0xFF, 0xD9];
    let png = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 9, 9];
    let mut file = vec![0u8; 40];
    file.extend_from_slice(&jpeg);
    file.extend_from_slice(&[7; 13]);
    let second = file.len();
    file.extend_from_slice(&png);
    assert_eq!(embedded_images(&file), vec![second, 40], "the last image first");
    assert!(embedded_images(&[0xFF, 0xD8, 0x00, 1, 2]).is_empty());
}
