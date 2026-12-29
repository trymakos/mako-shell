#![forbid(unsafe_code)]

//! Pure Rust domain for the extracted Mako shell.
//!
//! No OS, windowing, capture or GPU dependency belongs here. Theme preference,
//! the Dock's actions and the backdrop policy live in this crate.

mod action;
mod capability;
mod theme;

pub use action::DockAction;
pub use capability::{BackdropPreference, choose_tier};
pub use mako_core::{BackdropTier, Capabilities, QualityTier};
pub use theme::{AppearanceSource, ResolvedTheme, ThemePreference, resolve_dark};
