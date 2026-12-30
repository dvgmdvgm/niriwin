//! Monitor enumeration. Work area, bounds and effective DPI, read once per topology
//! change; the model turns these into viewports.

use crate::shell::win::rect_of;
use windows::core::{w, BOOL, GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    SetupDiDestroyDeviceInfoList, SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
    SetupDiOpenDevRegKey, SetupDiOpenDeviceInterfaceW, DICS_FLAG_GLOBAL, DIGCF_DEVICEINTERFACE,
    DIGCF_PRESENT, DIREG_DEV, SP_DEVICE_INTERFACE_DATA, SP_DEVINFO_DATA,
};
use windows::Win32::Devices::Display::{
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QueryDisplayConfig,
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DISPLAYCONFIG_TARGET_DEVICE_NAME, QDC_ONLY_ACTIVE_PATHS,
};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, LPARAM, RECT, TRUE};
use windows::Win32::System::Registry::{RegCloseKey, RegQueryValueExW, KEY_READ};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

use crate::model::edid;
use crate::model::ids::MonitorId;

/// `GUID_DEVINTERFACE_MONITOR`; the crate does not export it.
const GUID_DEVINTERFACE_MONITOR: GUID = GUID::from_u128(0xE6F07B5F_EE97_4A90_B076_33F57BF4EAA7);

#[derive(Clone, Debug)]
pub struct MonitorInfo {
    pub id: MonitorId,
    pub device: String,
    /// The full monitor rectangle, in virtual-desktop device coordinates.
    pub bounds: RECT,
    /// The usable extent - the monitor minus the taskbar and other appbars.
    pub work_area: RECT,
    /// Effective DPI. 96 = scale 100 %.
    pub dpi: u32,
    pub primary: bool,
    /// The monitor's EDID key (`model::edid`); None when the read failed.
    pub key: Option<String>,
    /// What the configurator calls it (`LC27G7xT · left`); None with the key.
    pub label: Option<String>,
}

fn wide_str(w: &[u16]) -> String {
    String::from_utf16_lossy(&w[..w.iter().position(|&c| c == 0).unwrap_or(w.len())])
}

/// `\\.\DISPLAYn` -> monitor device path, for every active display path.
fn device_paths() -> Vec<(String, Vec<u16>)> {
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None)
            != ERROR_SUCCESS
        {
            return Vec::new();
        }
        let mut out = Vec::new();
        for p in &paths[..np as usize] {
            let mut src = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            src.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            src.header.size = core::mem::size_of_val(&src) as u32;
            src.header.adapterId = p.sourceInfo.adapterId;
            src.header.id = p.sourceInfo.id;
            let mut tgt = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            tgt.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            tgt.header.size = core::mem::size_of_val(&tgt) as u32;
            tgt.header.adapterId = p.targetInfo.adapterId;
            tgt.header.id = p.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut src.header) != 0 || DisplayConfigGetDeviceInfo(&mut tgt.header) != 0 {
                continue;
            }
            let path = &tgt.monitorDevicePath;
            let path = &path[..path.iter().position(|&c| c == 0).unwrap_or(path.len())];
            out.push((wide_str(&src.viewGdiDeviceName), path.iter().copied().chain([0]).collect()));
        }
        out
    }
}

/// The `EDID` value of the monitor behind `path` (NUL-terminated wide); read access only.
fn edid_at(path: &[u16]) -> Option<Vec<u8>> {
    unsafe {
        let set = SetupDiGetClassDevsW(Some(&GUID_DEVINTERFACE_MONITOR), None, None, DIGCF_DEVICEINTERFACE | DIGCF_PRESENT).ok()?;
        let bytes = (|| {
            let mut itf = SP_DEVICE_INTERFACE_DATA { cbSize: core::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            SetupDiOpenDeviceInterfaceW(set, PCWSTR(path.as_ptr()), 0, Some(&mut itf)).ok()?;
            let mut dev = SP_DEVINFO_DATA { cbSize: core::mem::size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            // Fails with "buffer too small" by design: no detail buffer is wanted, only `dev`.
            let _ = SetupDiGetDeviceInterfaceDetailW(set, &itf, None, 0, None, Some(&mut dev));
            let key = SetupDiOpenDevRegKey(set, &dev, DICS_FLAG_GLOBAL.0, 0, DIREG_DEV, KEY_READ.0).ok()?;
            let mut buf = vec![0u8; 1024];
            let mut len = buf.len() as u32;
            let mut r = RegQueryValueExW(key, w!("EDID"), None, None, Some(buf.as_mut_ptr()), Some(&mut len));
            if r == ERROR_MORE_DATA {
                // A block with extensions: `len` now holds the size it needs.
                buf.resize(len as usize, 0);
                r = RegQueryValueExW(key, w!("EDID"), None, None, Some(buf.as_mut_ptr()), Some(&mut len));
            }
            let _ = RegCloseKey(key);
            (r == ERROR_SUCCESS).then(|| {
                buf.truncate(len as usize);
                buf
            })
        })();
        let _ = SetupDiDestroyDeviceInfoList(set);
        bytes
    }
}

/// One monitor's effective DPI, by the id the model knows it as - a `MonitorId` **is**
/// the `HMONITOR` (see [`collect`]), so this asks the OS rather than searching a copy of
/// the topology that a scale change may have moved on from.
///
/// 96 when the handle is stale, which is a monitor that has just been unplugged: the
/// surface about to be drawn on it is about to be taken down anyway.
/// The whole of a monitor, in virtual-desktop device coordinates; `None` for one that is gone.
pub fn bounds_of(id: MonitorId) -> Option<RECT> {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { GetMonitorInfoW(HMONITOR(id.0 as usize as *mut core::ffi::c_void), &mut info) }.as_bool().then_some(info.rcMonitor)
}

pub fn dpi_of(id: MonitorId) -> u32 {
    let (mut dpi_x, mut dpi_y) = (96u32, 96u32);
    let handle = HMONITOR(id.0 as usize as *mut core::ffi::c_void);
    match unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } {
        Ok(()) => dpi_x,
        Err(_) => 96,
    }
}

pub fn enumerate() -> Vec<MonitorInfo> {
    let mut out: Vec<MonitorInfo> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut out as *mut Vec<MonitorInfo> as isize),
        );
    }
    // Who they are is asked of the system once: it reads every monitor's EDID from its device's key, and the
    // pump asks every second. The same handles at the same places are the same monitors until told otherwise.
    let desk: Desk = out.iter().map(|m| (m.id, m.device.clone(), m.bounds)).collect();
    if let Some((_, names)) = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().filter(|k| k.0 == desk) {
        for (m, (k, label)) in out.iter_mut().zip(names) {
            (m.key, m.label) = (k.clone(), label.clone());
        }
        return out;
    }
    let paths = device_paths();
    let raw: Vec<_> = out
        .iter()
        .map(|m| {
            let path = paths.iter().find(|(d, _)| *d == m.device)?;
            Some(edid_at(&path.1)?)
        })
        .zip(&out)
        .map(|(b, m)| (b, rect_of(m.bounds)))
        .collect();
    let names = edid::keys(&raw);
    // One that did not answer is asked again: a monitor that wakes may be slow to say who it is.
    if !names.is_empty() && names.iter().all(|n| n.0.is_some()) {
        *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some((desk, names.clone()));
    }
    for (m, (k, label)) in out.iter_mut().zip(names) {
        (m.key, m.label) = (k, label);
    }
    out
}

type Desk = Vec<(MonitorId, String, RECT)>;

/// The monitors last seen and what [`edid::keys`] made of them.
static KNOWN: std::sync::Mutex<Option<(Desk, Vec<(Option<String>, Option<String>)>)>> = std::sync::Mutex::new(None);

/// The system said that the monitors, or anything about them, changed: they are asked who they are again.
pub fn forget() {
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

unsafe extern "system" fn collect(
    hmon: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<MonitorInfo>);

    let mut info = MONITORINFOEXW {
        monitorInfo: MONITORINFO {
            cbSize: core::mem::size_of::<MONITORINFOEXW>() as u32,
            ..Default::default()
        },
        ..Default::default()
    };
    if !GetMonitorInfoW(hmon, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO).as_bool() {
        return TRUE;
    }

    let device_len = info
        .szDevice
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.szDevice.len());

    let id = MonitorId(hmon.0 as usize as u64);
    out.push(MonitorInfo {
        id,
        device: String::from_utf16_lossy(&info.szDevice[..device_len]),
        bounds: info.monitorInfo.rcMonitor,
        work_area: info.monitorInfo.rcWork,
        // The id **is** the handle, so the one DPI read lives in [`dpi_of`] and this is
        // a caller of it rather than a second spelling of the same unsafe call.
        dpi: dpi_of(id),
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        key: None,
        label: None,
    });
    TRUE
}
