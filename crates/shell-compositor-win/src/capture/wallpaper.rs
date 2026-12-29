//! WallpaperBlur: the last-resort backdrop.
//!
//! Reads the current desktop wallpaper through SystemParametersInfoW, decodes
//! it with the pure-Rust `image` crate, and uploads it once. The glass shader
//! supplies the blur (through `GlassBlur`). If no decodable wallpaper exists,
//! a deterministic neutral gradient stands in and the status detail says so.

use std::path::PathBuf;

use image::imageops::FilterType;
use windows::Win32::Graphics::Direct3D11::{ID3D11ShaderResourceView, ID3D11Texture2D};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};

use super::Backdrop;
use crate::d3d::{create_srv, upload_rgba};
use crate::gpu::Gpu;
use shell_domain::BackdropTier;

pub fn capture(gpu: &Gpu, monitor_size: (u32, u32)) -> Result<Backdrop, String> {
    let (texture, size, detail) = match load(gpu, monitor_size) {
        Ok(loaded) => loaded,
        Err(reason) => {
            let size = (512u32, 288u32);
            let pixels = neutral_gradient(size.0, size.1);
            let texture = upload_rgba(gpu.device(), size.0, size.1, &pixels)
                .map_err(|error| format!("procedural wallpaper texture: {error}"))?;
            (
                texture,
                size,
                format!("stable neutral gradient; wallpaper unavailable ({reason})"),
            )
        }
    };
    let srv: ID3D11ShaderResourceView =
        create_srv(gpu.device(), &texture).map_err(|error| format!("wallpaper SRV: {error}"))?;
    Ok(Backdrop {
        tier: BackdropTier::WallpaperBlur,
        _texture: texture,
        srv,
        size,
        detail,
    })
}

fn load(
    gpu: &Gpu,
    monitor_size: (u32, u32),
) -> Result<(ID3D11Texture2D, (u32, u32), String), String> {
    let path = wallpaper_path().ok_or_else(|| "no wallpaper path".to_owned())?;
    let image =
        image::open(&path).map_err(|error| format!("decode {}: {error}", path.display()))?;
    let mut rgba = image.to_rgba8();
    let original = rgba.dimensions();
    let target = (
        monitor_size.0.clamp(64, 3840),
        monitor_size.1.clamp(64, 2160),
    );
    if original != target {
        rgba = image::imageops::resize(&rgba, target.0, target.1, FilterType::Triangle);
    }
    let size = rgba.dimensions();
    let texture = upload_rgba(gpu.device(), size.0, size.1, rgba.as_raw())
        .map_err(|error| format!("wallpaper texture: {error}"))?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "wallpaper".to_owned());
    Ok((
        texture,
        size,
        format!("decoded {name} {original:?} -> {}x{}", size.0, size.1),
    ))
}

fn wallpaper_path() -> Option<PathBuf> {
    let mut buffer = vec![0u16; 1024];
    // SAFETY: The buffer is live and sized for the UTF-16 path; no callback or
    // mutation of system settings is requested.
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buffer.len() as u32,
            Some(buffer.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    let end = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    let path = String::from_utf16_lossy(&buffer[..end]);
    (!path.trim().is_empty()).then(|| PathBuf::from(path))
}

fn neutral_gradient(width: u32, height: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let u = x as f32 / width.max(1) as f32;
            let v = y as f32 / height.max(1) as f32;
            let r = 0.05 + 0.10 * (1.0 - v) + 0.05 * (1.0 - u);
            let g = 0.08 + 0.17 * (1.0 - v) + 0.03 * u;
            let b = 0.18 + 0.30 * (1.0 - v) + 0.10 * u;
            pixels.extend_from_slice(&[
                (r * 255.0) as u8,
                (g * 255.0) as u8,
                (b * 255.0) as u8,
                255,
            ]);
        }
    }
    pixels
}
