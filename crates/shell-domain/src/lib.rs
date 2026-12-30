#![forbid(unsafe_code)]

//! Pure Rust domain for the extracted Mako shell.
//!
//! No OS, windowing, capture or GPU dependency belongs here. Theme preference,
//! the Dock application model, auto-hide visibility, multi-monitor rules,
//! shell-local i18n, and backdrop policy live in this crate.

mod action;
mod capability;
mod display;
mod dock;
mod i18n;
mod menu;
mod theme;
mod visibility;

pub use action::DockAction;
pub use capability::{BackdropPreference, choose_tier};
pub use display::{
    DisplayRect, DockAppsScope, DockDisplays, MonitorSpec, filters_by_display, reconcile_docks,
    target_displays,
};
pub use dock::{
    DockItem, DockModel, WindowId, WindowInfo, display_name_from_path, normalize_app_id,
};
pub use i18n::{DockStrings, EN_US, PT_BR, ShellLocale};
pub use mako_core::{BackdropTier, Capabilities, QualityTier};
pub use menu::{DockMenuAction, GlassMenuEntry, build_dock_menu, build_item_menu};
pub use theme::{AppearanceSource, ResolvedTheme, ThemePreference, resolve_dark};
pub use visibility::{
    DockHideMode, DockSlide, DockVisibility, HIDE_DELAY, NEAR_EDGE_DIPS, VisibilityInput,
    VisibilityState, is_fullscreen_rect,
};
