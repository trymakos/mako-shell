//! Pure geometry & anchor placement for the Dock's floating Liquid Glass context menu.
//!
//! Provenance: adapted from `X:\Projects\mako\shell\shell-ui\src\glass_menu.rs` at `bd5419d`.

use shell_domain::GlassMenuEntry;

use crate::layout::{PixelSize, RectF, ScreenRect};

pub const MENU_ITEM_HEIGHT_DIPS: f32 = 24.0;
pub const MENU_TEXT_DIPS: f32 = 13.0;
pub const MENU_SEPARATOR_HEIGHT_DIPS: f32 = 11.0;
pub const MENU_SHADOW_PAD_DIPS: f32 = 26.0;

/// Concentric `(outer_radius, inset, pill_radius)` in physical pixels.
#[inline]
pub fn concentric_menu_radii(scale: f32) -> (f32, f32, f32) {
    let inset = (6.0 * scale).round();
    let pill_radius = (MENU_ITEM_HEIGHT_DIPS * scale).round() * 0.5;
    (pill_radius + inset, inset, pill_radius)
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenuRowLayout {
    pub entry: GlassMenuEntry,
    pub rect: RectF,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GlassMenuLayout {
    pub scale: f32,
    pub monitor: ScreenRect,
    pub window: ScreenRect,
    pub canvas: PixelSize,
    pub pill: RectF,
    pub corner_radius: f32,
    pub row_pill_radius: f32,
    pub rows: Vec<MenuRowLayout>,
}

impl GlassMenuLayout {
    /// Returns the index of the enabled non-separator row containing `(x, y)` in canvas pixels.
    pub fn hit_row(&self, x: f32, y: f32) -> Option<usize> {
        self.rows.iter().enumerate().find_map(|(idx, row)| {
            if row.entry.is_separator || !row.entry.enabled {
                return None;
            }
            let r = row.rect;
            (x >= r.x && x < r.right() && y >= r.y && y < r.bottom()).then_some(idx)
        })
    }

    pub fn inside_pill(&self, x: f32, y: f32) -> bool {
        let p = self.pill;
        x >= p.x && x < p.right() && y >= p.y && y < p.bottom()
    }
}

/// Computes the floating Liquid Glass menu geometry anchored strictly above `rest_pill_top_y`.
pub fn compute_menu_layout(
    entries: &[GlassMenuEntry],
    anchor_x: i32,
    rest_pill_top_y: i32,
    monitor: ScreenRect,
    scale: f32,
) -> GlassMenuLayout {
    let (outer_r, inset, row_r) = concentric_menu_radii(scale);
    let pad = (MENU_SHADOW_PAD_DIPS * scale).round();
    let row_h = (MENU_ITEM_HEIGHT_DIPS * scale).round();
    let sep_h = (MENU_SEPARATOR_HEIGHT_DIPS * scale).round();

    let max_chars = entries
        .iter()
        .map(|e| e.label.chars().count())
        .max()
        .unwrap_or(10);
    let pill_w = ((max_chars as f32 * 7.6 + 46.0) * scale)
        .clamp(176.0 * scale, 290.0 * scale)
        .round();
    let inner_h: f32 = entries
        .iter()
        .map(|e| if e.is_separator { sep_h } else { row_h })
        .sum();
    let pill_h = (inner_h + inset * 2.0).round();

    let canvas_w = (pill_w + pad * 2.0).ceil() as i32;
    let canvas_h = (pill_h + pad * 2.0).ceil() as i32;
    let gap = (10.0 * scale).round() as i32;
    let edge_margin = (8.0 * scale).round() as i32;

    let min_x = monitor.x + edge_margin - pad as i32;
    let max_x = (monitor.right() - edge_margin - pill_w as i32 - pad as i32).max(min_x);
    let win_x = (anchor_x - canvas_w / 2).clamp(min_x, max_x);

    let above_pill_y = rest_pill_top_y - gap - pill_h as i32;
    let min_pill_y = monitor.y + edge_margin;
    let pill_screen_y = if above_pill_y >= min_pill_y {
        above_pill_y
    } else {
        (rest_pill_top_y + gap).min(monitor.bottom() - edge_margin - pill_h as i32)
    };
    let win_y = pill_screen_y - pad as i32;

    let pill = RectF::new(pad, pad, pill_w, pill_h);
    let mut rows = Vec::with_capacity(entries.len());
    let mut cy = pad + inset;
    for entry in entries {
        let h = if entry.is_separator { sep_h } else { row_h };
        rows.push(MenuRowLayout {
            entry: entry.clone(),
            rect: RectF::new(pad + inset, cy, pill_w - inset * 2.0, h),
        });
        cy += h;
    }

    GlassMenuLayout {
        scale,
        monitor,
        window: ScreenRect::new(win_x, win_y, canvas_w, canvas_h),
        canvas: PixelSize {
            width: canvas_w.max(1) as u32,
            height: canvas_h.max(1) as u32,
        },
        pill,
        corner_radius: outer_r,
        row_pill_radius: row_r,
        rows,
    }
}
