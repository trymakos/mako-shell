//! Pure software rasterizer for the Liquid Glass menu foreground (hover pill, checkmarks, text).
//!
//! Draws strictly onto a premultiplied BGRA `IconBitmap` blended on top of the D3D11 glass pass.

use fontdue::{Font, FontSettings};

use crate::dynamic_atlas::{IconBitmap, pack_premul};
use crate::menu_layout::{GlassMenuLayout, MENU_TEXT_DIPS};
use crate::paint::{Rgba, coverage, over, rounded_rect, segment};

/// Renders menu foreground content (hover lens pill, separators, checkmarks, labels).
pub fn render_menu_overlay(
    layout: &GlassMenuLayout,
    hovered_row: Option<usize>,
    dark: bool,
    font_bytes: Option<&[u8]>,
) -> IconBitmap {
    let w = layout.canvas.width.max(1);
    let h = layout.canvas.height.max(1);
    let mut buf = vec![[0.0f32; 4]; (w * h) as usize];
    let font = font_bytes.and_then(|bytes| Font::from_bytes(bytes, FontSettings::default()).ok());
    let scale = layout.scale;

    let text_ink: Rgba = if dark {
        [1.0, 1.0, 1.0, 0.92]
    } else {
        [0.08, 0.09, 0.12, 0.90]
    };
    let destructive_ink: Rgba = if dark {
        [1.0, 0.42, 0.40, 0.96]
    } else {
        [0.84, 0.14, 0.12, 0.95]
    };
    let sep_color: Rgba = if dark {
        [1.0, 1.0, 1.0, 0.14]
    } else {
        [0.0, 0.0, 0.0, 0.12]
    };
    let hover_fill: Rgba = if dark {
        [1.0, 1.0, 1.0, 0.18]
    } else {
        [0.05, 0.08, 0.14, 0.10]
    };
    let hover_destructive: Rgba = [0.92, 0.24, 0.22, 0.85];

    for (idx, row) in layout.rows.iter().enumerate() {
        let r = row.rect;
        if row.entry.is_separator {
            let cy = (r.y + r.height * 0.5).round();
            fill_rect(
                &mut buf,
                w,
                h,
                r.x + 8.0 * scale,
                cy,
                r.right() - 8.0 * scale,
                cy + 1.0,
                0.0,
                sep_color,
            );
            continue;
        }
        let is_hovered = hovered_row == Some(idx) && row.entry.enabled;
        if is_hovered {
            let fill = if row.entry.destructive {
                hover_destructive
            } else {
                hover_fill
            };
            fill_rect(
                &mut buf,
                w,
                h,
                r.x,
                r.y,
                r.right(),
                r.bottom(),
                layout.row_pill_radius,
                fill,
            );
        }
        let ink = if row.entry.destructive && is_hovered {
            [1.0, 1.0, 1.0, 0.98]
        } else if row.entry.destructive {
            destructive_ink
        } else {
            text_ink
        };
        if row.entry.checked {
            draw_checkmark(
                &mut buf,
                w,
                h,
                r.x + 11.0 * scale,
                r.y + r.height * 0.5,
                scale,
                ink,
            );
        }
        let text_x = r.x + 22.0 * scale;
        let text_size = MENU_TEXT_DIPS * scale;
        if let Some(ref font) = font {
            draw_font_text(
                &mut buf,
                w,
                h,
                font,
                &row.entry.label,
                text_x,
                r.y + r.height * 0.5,
                r.right() - 10.0 * scale,
                text_size,
                ink,
            );
        } else {
            // Headless fallback when no system TTF is supplied.
            let bar_w = (row.entry.label.chars().count() as f32 * 5.0 * scale)
                .min((r.width - 30.0 * scale).max(8.0));
            let cy = r.y + r.height * 0.5;
            fill_rect(
                &mut buf,
                w,
                h,
                text_x,
                cy - 2.0 * scale,
                text_x + bar_w,
                cy + 2.0 * scale,
                1.5 * scale,
                ink,
            );
        }
    }

    IconBitmap {
        width: w,
        height: h,
        pixels: buf.into_iter().map(pack_premul).collect(),
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rect(
    buf: &mut [[f32; 4]],
    w: u32,
    h: u32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
    color: Rgba,
) {
    let min_x = (x0.floor() as i32 - 1).clamp(0, w as i32) as u32;
    let max_x = (x1.ceil() as i32 + 1).clamp(0, w as i32) as u32;
    let min_y = (y0.floor() as i32 - 1).clamp(0, h as i32) as u32;
    let max_y = (y1.ceil() as i32 + 1).clamp(0, h as i32) as u32;
    for py in min_y..max_y {
        for px in min_x..max_x {
            let d = rounded_rect(px as f32 + 0.5, py as f32 + 0.5, x0, y0, x1, y1, radius);
            let a = coverage(d);
            if a > 0.0 {
                over(&mut buf[(py * w + px) as usize], color, a);
            }
        }
    }
}

fn draw_checkmark(buf: &mut [[f32; 4]], w: u32, h: u32, cx: f32, cy: f32, scale: f32, color: Rgba) {
    let ax = cx - 4.0 * scale;
    let ay = cy + 0.2 * scale;
    let bx = cx - 1.2 * scale;
    let by = cy + 3.0 * scale;
    let dx = cx + 4.2 * scale;
    let dy = cy - 3.2 * scale;
    let stroke = 0.85 * scale;
    let min_x = (ax.floor() as i32 - 2).clamp(0, w as i32) as u32;
    let max_x = (dx.ceil() as i32 + 2).clamp(0, w as i32) as u32;
    let min_y = (dy.floor() as i32 - 2).clamp(0, h as i32) as u32;
    let max_y = (by.ceil() as i32 + 2).clamp(0, h as i32) as u32;
    for py in min_y..max_y {
        for px in min_x..max_x {
            let fx = px as f32 + 0.5;
            let fy = py as f32 + 0.5;
            let d = segment(fx, fy, ax, ay, bx, by, stroke)
                .min(segment(fx, fy, bx, by, dx, dy, stroke));
            let a = coverage(d);
            if a > 0.0 {
                over(&mut buf[(py * w + px) as usize], color, a);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_font_text(
    buf: &mut [[f32; 4]],
    w: u32,
    h: u32,
    font: &Font,
    text: &str,
    start_x: f32,
    center_y: f32,
    max_x: f32,
    px_size: f32,
    color: Rgba,
) {
    let baseline = center_y + px_size * 0.34;
    let mut pen_x = start_x;
    for ch in text.chars() {
        let (metrics, bitmap) = font.rasterize(ch, px_size);
        if pen_x + metrics.advance_width > max_x {
            break;
        }
        let gx = (pen_x + metrics.xmin as f32).round() as i32;
        let gy = (baseline - metrics.height as f32 - metrics.ymin as f32).round() as i32;
        for row in 0..metrics.height {
            let py = gy + row as i32;
            if py < 0 || py >= h as i32 {
                continue;
            }
            for col in 0..metrics.width {
                let px = gx + col as i32;
                if px < 0 || px >= w as i32 {
                    continue;
                }
                let alpha = f32::from(bitmap[row * metrics.width + col]) / 255.0;
                if alpha > 0.0 {
                    over(&mut buf[(py as u32 * w + px as u32) as usize], color, alpha);
                }
            }
        }
        pen_x += metrics.advance_width;
    }
}
