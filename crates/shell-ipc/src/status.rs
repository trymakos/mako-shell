use serde::{Deserialize, Serialize};
use shell_domain::{DockDisplays, DockHideMode, ThemePreference};

/// Pixel dimensions reported by the host (physical pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct StatusSize {
    pub width: u32,
    pub height: u32,
}

/// A truthfully measured snapshot of the running Dock(s).
///
/// Counters are monotonic. A settled host reports `idle: true` and leaves both
/// `present_count` and `capture_count` unchanged between status requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ShellStatus {
    pub pid: u32,
    pub version: String,
    pub tier: String,
    pub requested_tier: String,
    pub capture_detail: String,
    pub theme: ThemePreference,
    pub dark: bool,
    pub renderer: String,
    pub adapter: String,
    pub canvas: StatusSize,
    pub surface: StatusSize,
    pub dpi: u32,
    pub dock_count: usize,
    pub tracked_apps: usize,
    pub hide_mode: DockHideMode,
    pub magnification: bool,
    pub displays: DockDisplays,
    pub present_count: u64,
    pub capture_count: u64,
    pub idle: bool,
    pub wda: String,
    pub settings_launch: String,
    pub ready: bool,
    pub exited: bool,
    pub theme_generation: u64,
    pub settings_generation: u64,
    pub config_generation: u64,
    pub uptime_ms: u64,
    pub pipe: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}
