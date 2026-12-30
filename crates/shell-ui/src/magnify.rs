//! macOS-style Dock magnification curve, springs, dynamic pill layout, and auto-hide slide.
//!
//! Provenance: adapted from `X:\Projects\mako\shell\shell-ui\src\dock_layout.rs` at `bd5419d`.

use std::f32::consts::FRAC_PI_2;

use shell_domain::{DockAction, DockItem, DockSlide};

use crate::layout::{CANVAS_MARGIN_DIP, PixelSize, RectF, ScreenRect, sdk_dock_style};

const SEPARATOR_GAP_DIP: f32 = 14.0;

/// Exact cosine-squared macOS Dock magnification curve.
#[inline]
pub fn magnification_curve(hover_x: f32, rest_cx: f32, max_mag: f32, radius: f32) -> f32 {
    if max_mag <= 1.001 {
        return 1.0;
    }
    let radius = radius.max(1.0);
    let dist = (hover_x - rest_cx).abs();
    if dist >= radius {
        return 1.0;
    }
    let c = ((dist / radius) * FRAC_PI_2).cos();
    1.0 + (max_mag - 1.0) * (c * c)
}

/// Critically damped 1D spring that settles strictly to zero velocity (0% idle cost).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring1D {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
}

impl Spring1D {
    const STIFFNESS: f32 = 28.0;
    const SETTLE: f32 = 0.002;

    pub const fn new(initial: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
        }
    }

    pub fn settled(&self) -> bool {
        (self.value - self.target).abs() < 1e-6 && self.velocity == 0.0
    }

    pub fn step(&mut self, dt: f32) -> bool {
        if self.settled() {
            return false;
        }
        let w = Self::STIFFNESS;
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
        self.value = self.target + x;
        self.velocity = v;
        true
    }
}

/// Result of hit-testing a canvas-local coordinate against a live `DockScene`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockHit {
    None,
    PillBackground,
    Item(usize),
}

/// Computed slot geometry for one live Dock application icon.
#[derive(Debug, Clone, PartialEq)]
pub struct DockIconSlot {
    pub app_id: String,
    pub display_name: String,
    pub builtin: Option<DockAction>,
    pub pinned: bool,
    pub is_running: bool,
    pub is_focused: bool,
    pub scale: f32,
    /// Visual icon bounds in canvas pixels (grows upward from the resting shelf).
    pub rect: RectF,
    /// Running indicator dot bounds beneath the icon when `is_running`.
    pub dot: Option<RectF>,
}

/// Complete live Dock layout frame (supports magnification, running dots, separator, auto-hide).
#[derive(Debug, Clone, PartialEq)]
pub struct DockScene {
    pub scale: f32,
    pub dpi: u32,
    pub monitor: ScreenRect,
    pub work: ScreenRect,
    pub window: ScreenRect,
    pub canvas: PixelSize,
    /// Resting pill rect (unmagnified, unslid) used for stable context-menu anchoring.
    pub rest_pill: RectF,
    /// Live glass pill rect (expands with magnification, shifts down with auto-hide slide).
    pub pill: RectF,
    pub separator: Option<RectF>,
    pub icons: Vec<DockIconSlot>,
    pub slide_progress: f32,
}

/// Owns per-item magnification springs and the auto-hide slide spring for one Dock surface.
#[derive(Debug, Clone)]
pub struct DockAnimator {
    magnification_enabled: bool,
    hover_x: Option<f32>,
    scales: Vec<(String, Spring1D)>,
    slide: DockSlide,
}

impl DockAnimator {
    pub fn new(magnification_enabled: bool) -> Self {
        Self {
            magnification_enabled,
            hover_x: None,
            scales: Vec::new(),
            slide: DockSlide::shown(),
        }
    }

    pub fn magnification_enabled(&self) -> bool {
        self.magnification_enabled
    }

    pub fn set_magnification_enabled(&mut self, enabled: bool) {
        self.magnification_enabled = enabled;
        if !enabled {
            for (_, spring) in &mut self.scales {
                spring.target = 1.0;
            }
        }
    }

    pub fn hover_x(&self) -> Option<f32> {
        self.hover_x
    }

    pub fn set_hover(&mut self, hover_x: Option<f32>) {
        self.hover_x = hover_x;
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        self.slide.set_hidden(hidden);
        if hidden {
            self.hover_x = None;
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.slide.is_hidden()
    }

    pub fn slide_value(&self) -> f32 {
        self.slide.value()
    }

    pub fn is_animating(&self) -> bool {
        !self.slide.settled() || self.scales.iter().any(|(_, s)| !s.settled())
    }

    fn sync_items(&mut self, items: &[DockItem]) {
        let mut next = Vec::with_capacity(items.len());
        for item in items {
            let existing = self
                .scales
                .iter()
                .find(|(id, _)| id == &item.app_id)
                .map(|(_, s)| *s)
                .unwrap_or_else(|| Spring1D::new(1.0));
            next.push((item.app_id.clone(), existing));
        }
        self.scales = next;
    }

    /// Updates targets and advances all springs by `dt` seconds. Returns `true` if still moving.
    pub fn step(
        &mut self,
        items: &[DockItem],
        dt: f32,
        dpi: u32,
        monitor: ScreenRect,
        work: ScreenRect,
        dark: bool,
    ) -> bool {
        self.sync_items(items);
        let metrics = Metrics::new(items, dpi, monitor, work, dark, self.magnification_enabled);
        let max_mag = if self.magnification_enabled {
            metrics.max_mag
        } else {
            1.0
        };
        let rest_centers = metrics.rest_centers(items);
        let mut moving = self.slide.step(dt);
        for ((_, spring), rest_cx) in self.scales.iter_mut().zip(rest_centers) {
            spring.target = match self.hover_x {
                Some(hx) if self.magnification_enabled && !self.slide.is_hidden() => {
                    magnification_curve(hx, rest_cx, max_mag, metrics.mag_radius)
                }
                _ => 1.0,
            };
            moving |= spring.step(dt);
        }
        moving
    }

    /// Computes the current frame's `DockScene` from current spring values.
    pub fn compute_scene(
        &self,
        items: &[DockItem],
        dpi: u32,
        monitor: ScreenRect,
        work: ScreenRect,
        dark: bool,
    ) -> DockScene {
        let m = Metrics::new(items, dpi, monitor, work, dark, self.magnification_enabled);
        let pinned_count = items.iter().take_while(|i| i.pinned).count();
        let has_sep = pinned_count > 0 && pinned_count < items.len();
        let sep_gap = if has_sep { m.sep_gap } else { 0.0 };

        let scales: Vec<f32> = items
            .iter()
            .map(|item| {
                self.scales
                    .iter()
                    .find(|(id, _)| id == &item.app_id)
                    .map(|(_, s)| s.value.clamp(1.0, m.max_mag))
                    .unwrap_or(1.0)
            })
            .collect();

        let live_content_w: f32 = if items.is_empty() {
            0.0
        } else {
            let widths: f32 = scales.iter().map(|s| m.icon * s).sum();
            let gaps = (items.len().saturating_sub(1)) as f32 * m.gap;
            widths + gaps + sep_gap
        };
        let pill_w = (live_content_w + m.pad_x * 2.0)
            .min(m.canvas_w - m.margin_x * 2.0)
            .max(m.rest_pill_w);
        let pill_x = ((m.canvas_w - pill_w) * 0.5).floor();
        let slide_dist = m.pill_h + m.edge_gap + 14.0 * m.scale;
        let slide_y = self.slide.value() * slide_dist;
        let pill_y = m.rest_pill_y + slide_y;

        let rest_pill = RectF::new(
            ((m.canvas_w - m.rest_pill_w) * 0.5).floor(),
            m.rest_pill_y,
            m.rest_pill_w,
            m.pill_h,
        );
        let pill = RectF::new(pill_x, pill_y, pill_w, m.pill_h);
        let shelf_bottom = pill_y + m.pill_h - m.pad_y - 3.0 * m.scale;

        let mut cursor = pill_x + (pill_w - live_content_w) * 0.5;
        let mut icons = Vec::with_capacity(items.len());
        let mut separator = None;
        for (idx, (item, &sc)) in items.iter().zip(&scales).enumerate() {
            if has_sep && idx == pinned_count {
                let sep_x = (cursor + sep_gap * 0.5 - 0.5).round();
                let sep_h = (m.pill_h * 0.72).round().max(1.0);
                let sep_y = (pill_y + (m.pill_h - sep_h) * 0.5).round();
                separator = Some(RectF::new(sep_x, sep_y, 1.0, sep_h));
                cursor += sep_gap;
            }
            let side = m.icon * sc;
            let rect = RectF::new(cursor, shelf_bottom - side, side, side);
            let dot = item.is_running().then(|| {
                let d = (m.indicator_radius * 2.0).max(3.0);
                RectF::new(
                    rect.x + (side - d) * 0.5,
                    pill_y + m.pill_h - d - 2.0 * m.scale,
                    d,
                    d,
                )
            });
            icons.push(DockIconSlot {
                app_id: item.app_id.clone(),
                display_name: item.display_name.clone(),
                builtin: item.builtin,
                pinned: item.pinned,
                is_running: item.is_running(),
                is_focused: item.is_focused,
                scale: sc,
                rect,
                dot,
            });
            cursor += side + m.gap;
        }

        DockScene {
            scale: m.scale,
            dpi,
            monitor,
            work,
            window: ScreenRect::new(m.window_x, m.window_y, m.canvas_w as i32, m.canvas_h as i32),
            canvas: PixelSize {
                width: m.canvas_w as u32,
                height: m.canvas_h as u32,
            },
            rest_pill,
            pill,
            separator,
            icons,
            slide_progress: self.slide.value(),
        }
    }
}

struct Metrics {
    scale: f32,
    icon: f32,
    gap: f32,
    pad_x: f32,
    pad_y: f32,
    edge_gap: f32,
    sep_gap: f32,
    max_mag: f32,
    mag_radius: f32,
    indicator_radius: f32,
    margin_x: f32,
    rest_pill_w: f32,
    pill_h: f32,
    rest_pill_y: f32,
    canvas_w: f32,
    canvas_h: f32,
    window_x: i32,
    window_y: i32,
}

impl Metrics {
    fn new(
        items: &[DockItem],
        dpi: u32,
        monitor: ScreenRect,
        work: ScreenRect,
        dark: bool,
        mag_enabled: bool,
    ) -> Self {
        let scale = dpi.max(1) as f32 / 96.0;
        let tokens = sdk_dock_style(dark);
        let icon = tokens.icon_size * scale;
        let gap = tokens.icon_gap * scale;
        let pad_x = tokens.pill_padding_x * scale;
        let pad_y = tokens.pill_padding_y * scale;
        let edge_gap = tokens.edge_gap * scale;
        let sep_gap = SEPARATOR_GAP_DIP * scale;
        let max_mag = if mag_enabled {
            tokens.max_magnification
        } else {
            1.0
        };
        let mag_radius = tokens.magnification_radius * scale;
        let indicator_radius = tokens.indicator_radius * scale;

        let pinned = items.iter().take_while(|i| i.pinned).count();
        let has_sep = pinned > 0 && pinned < items.len();
        let count = items.len() as f32;
        let rest_content_w = if items.is_empty() {
            0.0
        } else {
            count * icon + (count - 1.0) * gap + if has_sep { sep_gap } else { 0.0 }
        };
        let rest_pill_w = (rest_content_w + pad_x * 2.0).ceil();
        let pill_h = (icon + pad_y * 2.0 + 4.0 * scale).ceil();
        let margin_x = CANVAS_MARGIN_DIP * scale;
        let mag_extra_w = ((max_mag - 1.0) * icon * 2.6).ceil();
        let rise_h = ((max_mag - 1.0) * icon * 1.25).ceil();
        let top_margin = margin_x + rise_h;
        let bottom_margin = margin_x;

        let max_canvas_w = (monitor.width as f32).max(240.0);
        let canvas_w = (rest_pill_w + mag_extra_w + margin_x * 2.0)
            .ceil()
            .min(max_canvas_w)
            .max(1.0);
        let canvas_h = (top_margin + pill_h + bottom_margin).ceil().max(1.0);
        let window_x = work.x + ((work.width as f32 - canvas_w) * 0.5).floor() as i32;
        let window_y = (work.bottom() as f32 - edge_gap - top_margin - pill_h).floor() as i32;
        Self {
            scale,
            icon,
            gap,
            pad_x,
            pad_y,
            edge_gap,
            sep_gap,
            max_mag,
            mag_radius,
            indicator_radius,
            margin_x,
            rest_pill_w,
            pill_h,
            rest_pill_y: top_margin,
            canvas_w,
            canvas_h,
            window_x,
            window_y,
        }
    }

    fn rest_centers(&self, items: &[DockItem]) -> Vec<f32> {
        let pinned = items.iter().take_while(|i| i.pinned).count();
        let has_sep = pinned > 0 && pinned < items.len();
        let rest_pill_x = ((self.canvas_w - self.rest_pill_w) * 0.5).floor();
        let mut cursor = rest_pill_x + self.pad_x;
        let mut out = Vec::with_capacity(items.len());
        for idx in 0..items.len() {
            if has_sep && idx == pinned {
                cursor += self.sep_gap;
            }
            out.push(cursor + self.icon * 0.5);
            cursor += self.icon + self.gap;
        }
        out
    }
}

/// Hit-tests a canvas coordinate against the live Dock icons and glass pill.
pub fn hit_test_scene(scene: &DockScene, x: f32, y: f32) -> DockHit {
    if scene.slide_progress > 0.95 {
        return DockHit::None;
    }
    for (idx, slot) in scene.icons.iter().enumerate() {
        let r = slot.rect;
        if x >= r.x && x < r.right() && y >= r.y && y < r.bottom().max(scene.pill.bottom()) {
            return DockHit::Item(idx);
        }
    }
    let p = scene.pill;
    if x >= p.x && x < p.right() && y >= p.y && y < p.bottom() {
        return DockHit::PillBackground;
    }
    DockHit::None
}
