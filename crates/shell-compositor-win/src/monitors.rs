//! Multi-monitor enumeration, display refresh rate, and system locale helpers.
//!
//! Provenance: adapted from `X:\Projects\mako\shell\platform-windows\src\dock_edge.rs` at `bd5419d`.

use std::mem::size_of;

use shell_domain::{DisplayRect, MonitorSpec, ShellLocale};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW,
    HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

/// Enumerates all active physical displays with their DPI, work area, and primary flag.
pub(crate) fn enumerate_monitors() -> Vec<(HMONITOR, MonitorSpec)> {
    let mut out: Vec<(HMONITOR, MonitorSpec)> = Vec::new();
    // SAFETY: `enum_proc` appends into the live stack vector for the duration of this call.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enum_proc),
            LPARAM(&mut out as *mut Vec<(HMONITOR, MonitorSpec)> as isize),
        )
    };
    out.sort_by(|(_, a), (_, b)| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.monitor.x.cmp(&b.monitor.x))
            .then_with(|| a.monitor.y.cmp(&b.monitor.y))
    });
    out
}

unsafe extern "system" fn enum_proc(
    handle: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let out = unsafe { &mut *(lparam.0 as *mut Vec<(HMONITOR, MonitorSpec)>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` is stack-allocated with `cbSize` set properly.
    let ok =
        unsafe { GetMonitorInfoW(handle, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) };
    if !ok.as_bool() {
        return BOOL(1);
    }
    let m = info.monitorInfo.rcMonitor;
    let w = info.monitorInfo.rcWork;
    let primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;
    let name_len = info
        .szDevice
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(info.szDevice.len());
    let id = String::from_utf16_lossy(&info.szDevice[..name_len]);
    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    // SAFETY: Queries effective DPI for this live monitor handle.
    let dpi = if unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
        .is_ok()
        && dpi_x > 0
    {
        dpi_x
    } else {
        96
    };
    out.push((
        handle,
        MonitorSpec {
            id,
            is_primary: primary,
            monitor: DisplayRect::new(m.left, m.top, m.right - m.left, m.bottom - m.top),
            work: DisplayRect::new(w.left, w.top, w.right - w.left, w.bottom - w.top),
            dpi,
        },
    ));
    BOOL(1)
}

/// Returns the current display refresh rate in Hz (clamped to `60..=240`).
pub(crate) fn display_refresh_hz() -> u32 {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    // SAFETY: Reads the primary display's current mode into a live local.
    let ok = unsafe { EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut mode) };
    if ok.as_bool() && mode.dmDisplayFrequency >= 30 {
        mode.dmDisplayFrequency.clamp(60, 240)
    } else {
        60
    }
}

/// Detects the current user's preferred shell UI locale (`pt-*` -> `PtBr`, else `EnUs`).
pub(crate) fn detect_system_locale() -> ShellLocale {
    // SAFETY: Pure read-only query of current user's UI language identifier.
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    if (lang_id & 0x03FF) == 0x16 {
        ShellLocale::PtBr
    } else {
        ShellLocale::EnUs
    }
}
