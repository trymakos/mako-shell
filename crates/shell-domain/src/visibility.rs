//! Pure Dock visibility & auto-hide state machine plus critically damped slide spring.
//!
//! Provenance: extracted from `X:\Projects\mako\shell\shell-core\src\dock_visibility.rs`
//! at commit `bd5419d`.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::display::DisplayRect;

/// Automatic Dock hiding policy.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockHideMode {
    /// Always visible unless a full-screen app owns the display.
    #[default]
    Never,
    /// Hidden at rest; reveals when the pointer reaches the screen edge.
    Always,
    /// Visible until a normal window overlaps the Dock's resting rect.
    WhenCovered,
}

impl DockHideMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "never" | "off" => Some(Self::Never),
            "always" | "on" => Some(Self::Always),
            "when-covered" | "when_covered" | "auto" => Some(Self::WhenCovered),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Always => "always",
            Self::WhenCovered => "when-covered",
        }
    }
}

/// Grace period after the pointer leaves the Dock before it slides away.
pub const HIDE_DELAY: Duration = Duration::from_millis(260);
/// Band near the screen edge (DIPs) that keeps a reveal or open Dock alive.
pub const NEAR_EDGE_DIPS: f32 = 14.0;

/// Instantaneous host observations fed into `DockVisibility::update`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VisibilityInput {
    pub mode: DockHideMode,
    pub full_screen: bool,
    pub covered: bool,
    pub over_dock: bool,
    pub at_edge: bool,
    pub reveal_delay: Duration,
    pub near_edge: bool,
    pub receiving: bool,
    pub engaged: bool,
}

/// Actionable host directives returned by `DockVisibility::update`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibilityState {
    pub shown: bool,
    pub edge_trigger: bool,
    pub wake_at: Option<Duration>,
}

/// Pure time-driven visibility state machine (no timers, no polling).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockVisibility {
    shown: bool,
    reveal_at: Option<Duration>,
    hide_at: Option<Duration>,
}

impl Default for DockVisibility {
    fn default() -> Self {
        Self::new()
    }
}

impl DockVisibility {
    pub const fn new() -> Self {
        Self {
            shown: true,
            reveal_at: None,
            hide_at: None,
        }
    }

    pub const fn shown(&self) -> bool {
        self.shown
    }

    pub fn update(&mut self, input: VisibilityInput, now: Duration) -> VisibilityState {
        if input.full_screen && !input.engaged {
            *self = Self {
                shown: false,
                reveal_at: None,
                hide_at: None,
            };
            return self.state(false);
        }
        let hides_at_rest = match input.mode {
            DockHideMode::Never => false,
            DockHideMode::Always => true,
            DockHideMode::WhenCovered => input.covered,
        };
        if !hides_at_rest {
            *self = Self::new();
            return self.state(false);
        }

        let holding =
            input.over_dock || input.engaged || input.receiving || input.at_edge || input.near_edge;
        if self.shown {
            self.reveal_at = None;
            if holding {
                self.hide_at = None;
            } else if now >= *self.hide_at.get_or_insert(now + HIDE_DELAY) {
                self.shown = false;
                self.hide_at = None;
            }
        } else {
            self.hide_at = None;
            if input.over_dock || input.engaged || input.receiving {
                self.shown = true;
                self.reveal_at = None;
            } else if input.at_edge || (input.near_edge && self.reveal_at.is_some()) {
                if now >= *self.reveal_at.get_or_insert(now + input.reveal_delay) {
                    self.shown = true;
                    self.reveal_at = None;
                }
            } else {
                self.reveal_at = None;
            }
        }
        self.state(true)
    }

    fn state(&self, edge_trigger: bool) -> VisibilityState {
        VisibilityState {
            shown: self.shown,
            edge_trigger,
            wake_at: self.hide_at.or(self.reveal_at),
        }
    }
}

/// Critically damped slide progress (`0.0` = shown in place, `1.0` = slid off screen).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockSlide {
    value: f32,
    velocity: f32,
    target: f32,
}

impl Default for DockSlide {
    fn default() -> Self {
        Self::shown()
    }
}

impl DockSlide {
    const STIFFNESS: f32 = 20.0;
    const SHOW_STIFFNESS: f32 = 34.0;
    const SETTLE: f32 = 0.002;

    pub const fn shown() -> Self {
        Self {
            value: 0.0,
            velocity: 0.0,
            target: 0.0,
        }
    }

    pub const fn hidden() -> Self {
        Self {
            value: 1.0,
            velocity: 0.0,
            target: 1.0,
        }
    }

    pub const fn value(&self) -> f32 {
        self.value
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        self.target = if hidden { 1.0 } else { 0.0 };
    }

    pub fn is_hidden(&self) -> bool {
        self.target >= 1.0
    }

    pub fn settled(&self) -> bool {
        self.value == self.target && self.velocity == 0.0
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if self.settled() {
            return false;
        }
        let w = if self.is_hidden() {
            Self::STIFFNESS
        } else {
            Self::SHOW_STIFFNESS
        };
        let x0 = self.value - self.target;
        let v0 = self.velocity;
        let decay = (-w * dt).exp();
        let x = (x0 + (v0 + w * x0) * dt) * decay;
        let v = (v0 - (v0 + w * x0) * w * dt) * decay;
        if x.abs() < Self::SETTLE && v.abs() < Self::SETTLE * w {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        self.value = (self.target + x).clamp(0.0, 1.0);
        self.velocity = v;
        true
    }
}

/// Returns `true` when `window` covers the entire `monitor` rectangle (game/video fullscreen).
pub const fn is_fullscreen_rect(window: DisplayRect, monitor: DisplayRect) -> bool {
    window.x <= monitor.x
        && window.y <= monitor.y
        && window.right() >= monitor.right()
        && window.bottom() >= monitor.bottom()
}
