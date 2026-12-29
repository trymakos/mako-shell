use mako_core::{ColorMode, QualityTier, ThemeId};
use mako_theme::{DockStyle, ThemeSpec};
use shell_domain::DockAction;

/// Extra canvas around the glass pill for its shadow, lens and edge light.
pub const CANVAS_MARGIN_DIP: f32 = 52.0;
/// The square cell an icon is drawn in; its glyph is 48 DIP inside this.
pub const ICON_CELL_DIP: f32 = 56.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl ScreenRect {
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PixelSize {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(self) -> f32 {
        self.y + self.height
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct IconSlot {
    pub action: DockAction,
    /// The 48 DIP tappable glyph rectangle, in canvas pixels.
    pub rect: RectF,
    /// The larger cell drawn by the icon overlay, in canvas pixels.
    pub cell: RectF,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DockLayout {
    pub scale: f32,
    pub dpi: u32,
    pub monitor: ScreenRect,
    pub work: ScreenRect,
    pub window: ScreenRect,
    pub canvas: PixelSize,
    /// Glass pill in canvas pixels.
    pub pill: RectF,
    pub icons: Vec<IconSlot>,
    pub edge_gap: f32,
}

/// Read the Golden Gate Dock tokens from the pinned B5 SDK contract.
pub fn sdk_dock_style(dark: bool) -> DockStyle {
    let mode = if dark {
        ColorMode::Dark
    } else {
        ColorMode::Light
    };
    ThemeSpec::resolve(ThemeId::GoldenGate, mode, QualityTier::High).dock
}

/// Compute the Dock geometry in physical pixels.
///
/// The window is positioned at the bottom centre of `work`. It intentionally
/// includes the transparent shadow margin on every side; hit testing only
/// accepts the pill, and the host returns `HTTRANSPARENT` elsewhere.
pub fn compute(
    actions: &[DockAction],
    dpi: u32,
    monitor: ScreenRect,
    work: ScreenRect,
    dark: bool,
) -> DockLayout {
    let scale = dpi.max(1) as f32 / 96.0;
    let tokens = sdk_dock_style(dark);
    let icon = tokens.icon_size * scale;
    let gap = tokens.icon_gap * scale;
    let pad_x = tokens.pill_padding_x * scale;
    let pad_y = tokens.pill_padding_y * scale;
    let margin = CANVAS_MARGIN_DIP * scale;
    let edge_gap = tokens.edge_gap * scale;
    let count = actions.len() as f32;
    let content_w = if actions.is_empty() {
        0.0
    } else {
        count * icon + (count - 1.0) * gap
    };
    let pill_w = (content_w + pad_x * 2.0).ceil();
    let pill_h = (icon + pad_y * 2.0).ceil();
    let canvas_w = (pill_w + margin * 2.0).ceil();
    let canvas_h = (pill_h + margin * 2.0).ceil();
    let canvas_width = canvas_w.max(1.0) as i32;
    let canvas_height = canvas_h.max(1.0) as i32;
    let window_x = work.x + ((work.width as f32 - canvas_w) * 0.5).floor() as i32;
    let window_y = (work.bottom() as f32 - edge_gap - margin - pill_h).floor() as i32;
    let pill_x = ((canvas_w - pill_w) * 0.5).floor();
    let pill_y = margin;
    let content_x = pill_x + (pill_w - content_w) * 0.5;
    let glyph_y = pill_y + (pill_h - icon) * 0.5;
    let cell = ICON_CELL_DIP * scale;
    let mut icons = Vec::with_capacity(actions.len());
    for (index, action) in actions.iter().enumerate() {
        let x = content_x + index as f32 * (icon + gap);
        let rect = RectF::new(x, glyph_y, icon, icon);
        let cell_rect = RectF::new(
            rect.x + (icon - cell) * 0.5,
            rect.y + (icon - cell) * 0.5,
            cell,
            cell,
        );
        icons.push(IconSlot {
            action: *action,
            rect,
            cell: cell_rect,
        });
    }
    DockLayout {
        scale,
        dpi,
        monitor,
        work,
        window: ScreenRect::new(window_x, window_y, canvas_width, canvas_height),
        canvas: PixelSize {
            width: canvas_width as u32,
            height: canvas_height as u32,
        },
        pill: RectF::new(pill_x, pill_y, pill_w, pill_h),
        icons,
        edge_gap,
    }
}

/// Hit test a canvas-relative point. Only the pill and its icon columns are
/// interactive; the shadow margin passes through to what is behind.
pub fn hit_test(layout: &DockLayout, canvas_x: f32, canvas_y: f32) -> Option<DockAction> {
    let pill = layout.pill;
    if canvas_x < pill.x
        || canvas_x >= pill.right()
        || canvas_y < pill.y
        || canvas_y >= pill.bottom()
    {
        return None;
    }
    let gap = layout
        .icons
        .first()
        .map(|slot| {
            if layout.icons.len() > 1 {
                layout.icons[1].rect.x - slot.rect.right()
            } else {
                0.0
            }
        })
        .unwrap_or(0.0);
    for slot in &layout.icons {
        let left = slot.rect.x - gap * 0.5;
        let right = slot.rect.right() + gap * 0.5;
        if canvas_x >= left && canvas_x < right {
            return Some(slot.action);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: ScreenRect = ScreenRect::new(0, 0, 1920, 1080);
    const WORK: ScreenRect = ScreenRect::new(0, 0, 1920, 1040);
    const ACTIONS: [DockAction; 4] = [
        DockAction::Files,
        DockAction::Settings,
        DockAction::Terminal,
        DockAction::Notes,
    ];

    #[test]
    fn uses_the_b5_golden_gate_tokens() {
        let style = sdk_dock_style(false);
        assert!((style.icon_size - 48.0).abs() < 0.01);
        assert!((style.icon_gap - 6.5).abs() < 0.01);
        assert!((style.pill_padding_x - 15.0).abs() < 0.01);
        assert!((style.edge_gap - 8.0).abs() < 0.01);
    }

    #[test]
    fn layout_is_centred_and_inside_the_work_area() {
        let layout = compute(&ACTIONS, 96, MONITOR, WORK, false);
        assert_eq!(layout.scale, 1.0);
        assert_eq!(layout.pill.width, 242.0);
        assert_eq!(layout.pill.height, 61.0);
        assert_eq!(layout.canvas.width, 346);
        assert_eq!(layout.window.width, 346);
        assert_eq!(layout.window.x, 787);
        assert_eq!(layout.window.width, layout.canvas.width as i32);
        let centre = layout.pill.x + layout.pill.width * 0.5;
        let first = layout.icons.first().expect("first icon");
        let last = layout.icons.last().expect("last icon");
        let icon_centre =
            (first.rect.x + first.rect.width * 0.5 + last.rect.x + last.rect.width * 0.5) * 0.5;
        assert!((centre - icon_centre).abs() < 0.51);
        let pill_bottom = layout.window.y as f32 + layout.pill.bottom();
        let expected_bottom = WORK.bottom() as f32 - 8.0;
        assert!((pill_bottom - expected_bottom).abs() < 0.01);
    }

    #[test]
    fn dpi_scales_the_surface_and_icons() {
        let layout = compute(&ACTIONS, 144, MONITOR, WORK, true);
        assert_eq!(layout.scale, 1.5);
        assert_eq!(layout.icons[0].rect.width, 72.0);
        assert_eq!(layout.icons[0].cell.width, 84.0);
        assert_eq!(layout.canvas.width, 519);
        assert_eq!(layout.canvas.height, 248);
    }

    #[test]
    fn hit_testing_accepts_icon_columns_and_rejects_shadow_margin() {
        let layout = compute(&ACTIONS, 96, MONITOR, WORK, false);
        let slot = &layout.icons[1];
        assert_eq!(
            hit_test(&layout, slot.rect.x + 2.0, slot.rect.y + 2.0),
            Some(DockAction::Settings)
        );
        assert_eq!(hit_test(&layout, 2.0, 2.0), None);
        assert_eq!(
            hit_test(&layout, layout.pill.x + 1.0, layout.pill.y + 1.0),
            None
        );
    }
}
