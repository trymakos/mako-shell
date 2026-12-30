//! Dynamic premultiplied BGRA icon atlas mixing real OS bitmaps and procedural fallbacks.
//!
//! Provenance: `downscale_area_premul` adapted from `X:\Projects\mako\shell\platform-windows\src\icons.rs`
//! at commit `bd5419d`.

use std::collections::HashMap;

use shell_domain::DockItem;

use crate::icons::build_icon_atlas;
use crate::paint::{circle, coverage, mix, over, rgb, rounded_rect};

/// Premultiplied BGRA bitmap (`0xAARRGGBB` in `u32` little-endian = `[B, G, R, A]` bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconBitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

/// High-quality box/area downscaler over premultiplied BGRA pixels.
pub fn downscale_area_premul(src: IconBitmap, target_side: u32) -> IconBitmap {
    let target = target_side.max(1);
    if src.width == 0 || src.height == 0 || src.pixels.len() < (src.width * src.height) as usize {
        return IconBitmap {
            width: target,
            height: target,
            pixels: vec![0; (target * target) as usize],
        };
    }
    if src.width == target && src.height == target {
        return src;
    }
    let mut out = vec![0u32; (target * target) as usize];
    let sx_scale = src.width as f32 / target as f32;
    let sy_scale = src.height as f32 / target as f32;
    for dy in 0..target {
        let y0 = (dy as f32 * sy_scale).floor() as u32;
        let y1 = (((dy + 1) as f32 * sy_scale).ceil() as u32).clamp(y0 + 1, src.height);
        for dx in 0..target {
            let x0 = (dx as f32 * sx_scale).floor() as u32;
            let x1 = (((dx + 1) as f32 * sx_scale).ceil() as u32).clamp(x0 + 1, src.width);
            let mut b_acc = 0u64;
            let mut g_acc = 0u64;
            let mut r_acc = 0u64;
            let mut a_acc = 0u64;
            let mut count = 0u64;
            for sy in y0..y1 {
                let row = (sy * src.width) as usize;
                for sx in x0..x1 {
                    let px = src.pixels[row + sx as usize];
                    b_acc += u64::from(px & 0xFF);
                    g_acc += u64::from((px >> 8) & 0xFF);
                    r_acc += u64::from((px >> 16) & 0xFF);
                    a_acc += u64::from((px >> 24) & 0xFF);
                    count += 1;
                }
            }
            let c = count.max(1);
            let b = ((b_acc + c / 2) / c).min(255) as u32;
            let g = ((g_acc + c / 2) / c).min(255) as u32;
            let r = ((r_acc + c / 2) / c).min(255) as u32;
            let a = ((a_acc + c / 2) / c).min(255) as u32;
            out[(dy * target + dx) as usize] = (a << 24) | (r << 16) | (g << 8) | b;
        }
    }
    IconBitmap {
        width: target,
        height: target,
        pixels: out,
    }
}

/// GPU-ready single-row icon atlas containing one cell per Dock item plus helper sprites
/// (running indicator dot and solid white pixel for separators).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DynamicAtlas {
    pub width: u32,
    pub height: u32,
    pub cell: u32,
    pub item_count: usize,
    pub pixels: Vec<u32>,
}

impl DynamicAtlas {
    pub fn item_uv(&self, index: usize) -> [f32; 4] {
        self.tile_uv(index)
    }

    pub fn dot_uv(&self) -> [f32; 4] {
        self.tile_uv(self.item_count)
    }

    pub fn solid_uv(&self) -> [f32; 4] {
        self.tile_uv(self.item_count + 1)
    }

    fn tile_uv(&self, column: usize) -> [f32; 4] {
        let x = column as u32 * self.cell;
        let w = self.width.max(1) as f32;
        [x as f32 / w, 0.0, (x + self.cell) as f32 / w, 1.0]
    }
}

/// Builds a crisp 96-to-128 px-per-cell atlas for all current Dock items.
pub fn build_dynamic_atlas(
    items: &[DockItem],
    os_icons: &HashMap<String, IconBitmap>,
    dark: bool,
    scale: f32,
) -> DynamicAtlas {
    let cell = ((84.0 * scale.max(1.0)).round() as u32).clamp(64, 128);
    let cols = (items.len() + 2) as u32;
    let width = cols * cell;
    let height = cell;
    let mut pixels = vec![0u32; (width * height) as usize];

    for (idx, item) in items.iter().enumerate() {
        let tile = if let Some(raw) = os_icons.get(&item.app_id) {
            downscale_area_premul(raw.clone(), cell)
        } else if let Some(action) = item.builtin {
            let single = build_icon_atlas(&[action], dark, cell as f32 / 56.0);
            extract_row0_tile(&single.pixels, single.width, single.cell, cell)
        } else {
            fallback_app_tile(&item.app_id, cell)
        };
        blit_tile(&mut pixels, width, idx as u32 * cell, &tile);
    }

    // Tile N: crisp antialiased white circle (tinted by shader for running indicator dots).
    let dot_tile = render_dot_tile(cell);
    blit_tile(&mut pixels, width, items.len() as u32 * cell, &dot_tile);

    // Tile N+1: opaque white square (tinted by shader for separator hairlines).
    let solid_tile = IconBitmap {
        width: cell,
        height: cell,
        pixels: vec![0xFFFF_FFFF; (cell * cell) as usize],
    };
    blit_tile(
        &mut pixels,
        width,
        (items.len() + 1) as u32 * cell,
        &solid_tile,
    );

    DynamicAtlas {
        width,
        height,
        cell,
        item_count: items.len(),
        pixels,
    }
}

fn extract_row0_tile(src: &[u32], src_w: u32, src_cell: u32, target: u32) -> IconBitmap {
    let mut tile = vec![0u32; (src_cell * src_cell) as usize];
    for y in 0..src_cell {
        let srow = (y * src_w) as usize;
        let drow = (y * src_cell) as usize;
        tile[drow..drow + src_cell as usize].copy_from_slice(&src[srow..srow + src_cell as usize]);
    }
    downscale_area_premul(
        IconBitmap {
            width: src_cell,
            height: src_cell,
            pixels: tile,
        },
        target,
    )
}

fn blit_tile(dst: &mut [u32], dst_w: u32, dst_x: u32, tile: &IconBitmap) {
    for y in 0..tile.height {
        let srow = (y * tile.width) as usize;
        let drow = (y * dst_w + dst_x) as usize;
        dst[drow..drow + tile.width as usize]
            .copy_from_slice(&tile.pixels[srow..srow + tile.width as usize]);
    }
}

fn render_dot_tile(cell: u32) -> IconBitmap {
    let mut pixels = vec![0u32; (cell * cell) as usize];
    let c = cell as f32 * 0.5;
    let r = cell as f32 * 0.36;
    for y in 0..cell {
        for x in 0..cell {
            let d = circle(x as f32 + 0.5, y as f32 + 0.5, c, c, r);
            let a = (coverage(d) * 255.0).round() as u32;
            pixels[(y * cell + x) as usize] = (a << 24) | (a << 16) | (a << 8) | a;
        }
    }
    IconBitmap {
        width: cell,
        height: cell,
        pixels,
    }
}

fn fallback_app_tile(app_id: &str, cell: u32) -> IconBitmap {
    let mut hash: u32 = 2166136261;
    for b in app_id.as_bytes() {
        hash = (hash ^ u32::from(*b)).wrapping_mul(16777619);
    }
    let palette = [
        (rgb(0.26, 0.56, 0.96), rgb(0.12, 0.34, 0.78)),
        (rgb(0.32, 0.74, 0.52), rgb(0.16, 0.50, 0.34)),
        (rgb(0.92, 0.52, 0.24), rgb(0.74, 0.32, 0.14)),
        (rgb(0.64, 0.40, 0.94), rgb(0.42, 0.22, 0.74)),
        (rgb(0.86, 0.32, 0.48), rgb(0.64, 0.18, 0.32)),
    ];
    let (top, bot) = palette[(hash as usize) % palette.len()];
    let mut pixels = vec![0u32; (cell * cell) as usize];
    let scale = cell as f32 / 56.0;
    for y in 0..cell {
        for x in 0..cell {
            let lx = (x as f32 + 0.5) / scale;
            let ly = (y as f32 + 0.5) / scale;
            let mut out = [0.0f32; 4];
            let body = rounded_rect(lx, ly, 7.0, 7.0, 49.0, 49.0, 12.0);
            let t = ((ly - 7.0) / 42.0).clamp(0.0, 1.0);
            let a = coverage(body * scale);
            if a > 0.0 {
                over(&mut out, mix(top, bot, t), a);
            }
            let glyph = circle(lx, ly, 28.0, 28.0, 9.0);
            let ga = coverage(glyph * scale);
            if ga > 0.0 {
                over(&mut out, [1.0, 1.0, 1.0, 0.85], ga);
            }
            pixels[(y * cell + x) as usize] = pack_premul(out);
        }
    }
    IconBitmap {
        width: cell,
        height: cell,
        pixels,
    }
}

pub(crate) fn pack_premul(c: [f32; 4]) -> u32 {
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (ch(c[3]) << 24) | (ch(c[0]) << 16) | (ch(c[1]) << 8) | ch(c[2])
}
