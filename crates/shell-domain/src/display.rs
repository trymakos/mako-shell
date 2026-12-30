//! Multi-monitor Dock placement & reconciliation rules.
//!
//! Provenance: extracted from `X:\Projects\mako\shell\shell-core\src\display.rs` at `bd5419d`.

use serde::{Deserialize, Serialize};

/// Integer screen-space rectangle in physical desktop pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DisplayRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl DisplayRect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn right(self) -> i32 {
        self.x + self.width
    }

    pub const fn bottom(self) -> i32 {
        self.y + self.height
    }

    pub const fn intersects(self, other: Self) -> bool {
        self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }
}

/// Platform-agnostic description of one physical display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorSpec {
    pub id: String,
    pub is_primary: bool,
    pub monitor: DisplayRect,
    pub work: DisplayRect,
    pub dpi: u32,
}

/// Which displays receive a Dock surface.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockDisplays {
    /// Only the primary display.
    Main,
    /// Every connected display gets its own Dock.
    #[default]
    All,
}

impl DockDisplays {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "main" | "primary" => Some(Self::Main),
            "all" | "multi" => Some(Self::All),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::All => "all",
        }
    }
}

/// Which running apps appear on each Dock when multiple displays have Docks.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockAppsScope {
    #[default]
    AllDisplays,
    ThisDisplay,
}

/// Whether a Dock filters running apps by its own display.
pub const fn filters_by_display(displays: DockDisplays, scope: DockAppsScope) -> bool {
    matches!(displays, DockDisplays::All) && matches!(scope, DockAppsScope::ThisDisplay)
}

/// Selects the ordered monitors that should host a Dock (primary first, then left-to-right).
pub fn target_displays(displays: DockDisplays, all: &[MonitorSpec]) -> Vec<MonitorSpec> {
    let mut list: Vec<MonitorSpec> = match displays {
        DockDisplays::Main => all
            .iter()
            .find(|m| m.is_primary)
            .or_else(|| all.first())
            .cloned()
            .into_iter()
            .collect(),
        DockDisplays::All => all.to_vec(),
    };
    list.sort_by(|a, b| {
        b.is_primary
            .cmp(&a.is_primary)
            .then_with(|| a.monitor.x.cmp(&b.monitor.x))
            .then_with(|| a.monitor.y.cmp(&b.monitor.y))
    });
    list
}

/// Computes `(to_start, to_stop)` display IDs to reconcile running Docks with connected displays.
pub fn reconcile_docks(running: &[String], wanted: &[String]) -> (Vec<String>, Vec<String>) {
    let start = wanted
        .iter()
        .filter(|id| !running.contains(id))
        .cloned()
        .collect();
    let stop = running
        .iter()
        .filter(|id| !wanted.contains(id))
        .cloned()
        .collect();
    (start, stop)
}
