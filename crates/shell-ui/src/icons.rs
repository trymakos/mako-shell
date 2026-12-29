use shell_domain::DockAction;

use crate::layout::ICON_CELL_DIP;
use crate::paint::{Rgba, circle, coverage, gear, mix, over, rgb, rounded_rect, segment};

/// A CPU-built RGBA (premultiplied BGRA in memory) icon atlas.
///
/// Layout: one column per action, row 0 at rest and row 1 under the pointer.
/// Textures are uploaded once and sampled by the compositor's overlay shader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconAtlas {
    pub width: u32,
    pub height: u32,
    pub cell: u32,
    pub pixels: Vec<u32>,
}

impl IconAtlas {
    /// Normalised `(u0, v0, u1, v1)` for `index`, picking the hover row.
    pub fn uv_rect(&self, index: usize, hovered: bool) -> [f32; 4] {
        let row = u32::from(hovered);
        let x = index as u32 * self.cell;
        let y = row * self.cell;
        let w = self.width.max(1) as f32;
        let h = self.height.max(1) as f32;
        [
            x as f32 / w,
            y as f32 / h,
            (x + self.cell) as f32 / w,
            (y + self.cell) as f32 / h,
        ]
    }
}

/// Paint the icon atlas. `scale` is physical pixels per DIP.
pub fn build_icon_atlas(actions: &[DockAction], dark: bool, scale: f32) -> IconAtlas {
    let cell = ((ICON_CELL_DIP * scale).round() as u32).max(1);
    let columns = actions.len().max(1) as u32;
    let width = columns * cell;
    let height = cell * 2;
    let mut pixels = vec![0u32; (width * height) as usize];
    for (column, action) in actions.iter().enumerate() {
        for row in 0..2u32 {
            let hovered = row == 1;
            for y in 0..cell {
                for x in 0..cell {
                    let lx = (x as f32 + 0.5) * ICON_CELL_DIP / cell as f32;
                    let ly = (y as f32 + 0.5) * ICON_CELL_DIP / cell as f32;
                    let mut out = [0.0f32; 4];
                    if hovered {
                        let backdrop = rounded_rect(lx, ly, 2.0, 2.0, 54.0, 54.0, 14.0);
                        let color = if dark {
                            [1.0, 1.0, 1.0, 0.18]
                        } else {
                            [0.08, 0.10, 0.14, 0.09]
                        };
                        paint(&mut out, backdrop, color, scale);
                    }
                    draw_icon(&mut out, *action, lx, ly, scale);
                    let at = ((row * cell + y) * width + column as u32 * cell + x) as usize;
                    pixels[at] = pack(out);
                }
            }
        }
    }
    IconAtlas {
        width,
        height,
        cell,
        pixels,
    }
}

fn paint(dst: &mut [f32; 4], distance_dips: f32, color: Rgba, scale: f32) {
    let alpha = coverage(distance_dips * scale);
    if alpha > 0.0 {
        over(dst, color, alpha);
    }
}

fn draw_icon(out: &mut [f32; 4], action: DockAction, lx: f32, ly: f32, scale: f32) {
    match action {
        DockAction::Files => files(out, lx, ly, scale),
        DockAction::Settings => settings(out, lx, ly, scale),
        DockAction::Terminal => terminal(out, lx, ly, scale),
        DockAction::Notes => notes(out, lx, ly, scale),
    }
}

fn files(out: &mut [f32; 4], lx: f32, ly: f32, scale: f32) {
    let tab = rounded_rect(lx, ly, 10.0, 12.0, 28.0, 24.0, 4.0);
    paint(out, tab, rgb(0.38, 0.69, 1.0), scale);
    let body = rounded_rect(lx, ly, 8.0, 20.0, 48.0, 45.0, 5.0);
    let t = ((ly - 20.0) / 25.0).clamp(0.0, 1.0);
    paint(
        out,
        body,
        mix(rgb(0.29, 0.62, 0.99), rgb(0.10, 0.34, 0.82), t),
        scale,
    );
    paint(
        out,
        rounded_rect(lx, ly, 12.0, 23.0, 44.0, 24.4, 0.7),
        [1.0, 1.0, 1.0, 0.28],
        scale,
    );
    paint(
        out,
        rounded_rect(lx, ly, 15.0, 41.2, 41.0, 42.6, 0.7),
        [0.0, 0.08, 0.25, 0.20],
        scale,
    );
}

fn settings(out: &mut [f32; 4], lx: f32, ly: f32, scale: f32) {
    let body = rounded_rect(lx, ly, 8.0, 8.0, 48.0, 48.0, 11.0);
    let t = ((ly - 8.0) / 40.0).clamp(0.0, 1.0);
    paint(
        out,
        body,
        mix(rgb(0.64, 0.68, 0.76), rgb(0.33, 0.37, 0.45), t),
        scale,
    );
    paint(out, body.abs() - 0.6, [1.0, 1.0, 1.0, 0.28], scale);
    paint(
        out,
        gear(lx, ly, 28.0, 28.0, 9.2, 13.2, 8.0, 4.0),
        rgb(0.94, 0.95, 0.98),
        scale,
    );
    paint(
        out,
        circle(lx, ly, 28.0, 28.0, 6.7).abs() - 0.35,
        [0.25, 0.28, 0.34, 0.6],
        scale,
    );
}

fn terminal(out: &mut [f32; 4], lx: f32, ly: f32, scale: f32) {
    let body = rounded_rect(lx, ly, 6.0, 6.0, 50.0, 50.0, 10.0);
    let t = ((ly - 6.0) / 44.0).clamp(0.0, 1.0);
    paint(
        out,
        body,
        mix(rgb(0.13, 0.14, 0.17), rgb(0.03, 0.04, 0.06), t),
        scale,
    );
    paint(out, body.abs() - 0.6, [0.48, 0.53, 0.63, 0.65], scale);
    let prompt = rgb(0.93, 0.94, 0.96);
    paint(
        out,
        segment(lx, ly, 17.0, 19.0, 26.0, 28.0, 2.3),
        prompt,
        scale,
    );
    paint(
        out,
        segment(lx, ly, 26.0, 28.0, 17.0, 37.0, 2.3),
        prompt,
        scale,
    );
    paint(
        out,
        segment(lx, ly, 31.0, 37.0, 41.0, 37.0, 2.1),
        rgb(0.34, 0.64, 1.0),
        scale,
    );
}

fn notes(out: &mut [f32; 4], lx: f32, ly: f32, scale: f32) {
    let body = rounded_rect(lx, ly, 7.0, 6.0, 49.0, 50.0, 8.0);
    let t = ((ly - 6.0) / 44.0).clamp(0.0, 1.0);
    paint(
        out,
        body,
        mix(rgb(1.0, 0.99, 0.96), rgb(0.92, 0.89, 0.82), t),
        scale,
    );
    let band = body.max(ly - 21.0);
    let bt = ((ly - 6.0) / 15.0).clamp(0.0, 1.0);
    paint(
        out,
        band,
        mix(rgb(1.0, 0.83, 0.36), rgb(0.99, 0.69, 0.22), bt),
        scale,
    );
    let line = [0.33, 0.34, 0.38, 0.52];
    paint(
        out,
        rounded_rect(lx, ly, 16.0, 29.0, 42.0, 30.6, 0.8),
        line,
        scale,
    );
    paint(
        out,
        rounded_rect(lx, ly, 16.0, 35.0, 42.0, 36.6, 0.8),
        line,
        scale,
    );
    paint(
        out,
        rounded_rect(lx, ly, 16.0, 41.0, 35.0, 42.6, 0.8),
        line,
        scale,
    );
    paint(out, body.abs() - 0.5, [0.55, 0.52, 0.45, 0.35], scale);
}

fn pack(color: [f32; 4]) -> u32 {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    channel(color[2])
        | (channel(color[1]) << 8)
        | (channel(color[0]) << 16)
        | (channel(color[3]) << 24)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIONS: [DockAction; 4] = [
        DockAction::Files,
        DockAction::Settings,
        DockAction::Terminal,
        DockAction::Notes,
    ];

    #[test]
    fn atlas_has_two_rows_per_action_and_opaque_pixels() {
        let atlas = build_icon_atlas(&ACTIONS, false, 1.0);
        assert_eq!((atlas.width, atlas.height, atlas.cell), (224, 112, 56));
        assert_eq!(atlas.pixels.len(), 224 * 112);
        let visible = atlas
            .pixels
            .iter()
            .filter(|pixel| (**pixel >> 24) > 0)
            .count();
        assert!(visible > 4_000, "only {visible} visible pixels");
        assert!(atlas.pixels.iter().any(|pixel| (*pixel >> 24) == 255));
    }

    #[test]
    fn hover_row_differs_from_rest_and_scale_changes_cell_size() {
        let atlas = build_icon_atlas(&ACTIONS, true, 1.0);
        let cell = atlas.cell as usize;
        let row = cell * atlas.width as usize;
        let rest = &atlas.pixels[..row];
        let hovered = &atlas.pixels[row..row * 2];
        assert_ne!(rest, hovered);
        let scaled = build_icon_atlas(&ACTIONS, true, 1.5);
        assert_eq!(scaled.cell, 84);
        assert_eq!((scaled.width, scaled.height), (336, 168));
    }

    #[test]
    fn uv_rects_select_columns_and_rows() {
        let atlas = build_icon_atlas(&ACTIONS, false, 1.0);
        let uv = atlas.uv_rect(2, true);
        assert!((uv[0] - 0.5).abs() < 1e-6);
        assert!((uv[1] - 0.5).abs() < 1e-6);
        assert!((uv[2] - 0.75).abs() < 1e-6);
        assert!((uv[3] - 1.0).abs() < 1e-6);
    }
}
