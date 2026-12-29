//! Backdrop capture and the real fallback chain.
//!
//! Tiers are probed by making a real capture attempt, not by trusting an
//! advertised flag. `Auto` starts with all three SDK capabilities advertised;
//! when a tier fails it is cleared and [`shell_domain::choose_tier`] selects
//! the next one. A forced tier advertises only that tier for diagnosis.

mod dxgi;
mod wallpaper;
mod wgc;

use shell_domain::{BackdropPreference, BackdropTier, Capabilities, QualityTier, choose_tier};
use shell_ui::ScreenRect;
use windows::Win32::Graphics::Direct3D11::{ID3D11ShaderResourceView, ID3D11Texture2D};
use windows::Win32::Graphics::Gdi::HMONITOR;

use crate::gpu::Gpu;
use crate::logging::log;

pub struct Backdrop {
    pub tier: BackdropTier,
    /// Keeps the texture alive while `srv` and the blurred copy exist.
    pub _texture: ID3D11Texture2D,
    pub srv: ID3D11ShaderResourceView,
    pub size: (u32, u32),
    pub detail: String,
}

pub struct CaptureOutcome {
    pub backdrop: Backdrop,
    pub tried: Vec<String>,
}

pub fn capture_backdrop(
    gpu: &Gpu,
    monitor: HMONITOR,
    monitor_rect: ScreenRect,
    preference: BackdropPreference,
) -> Result<CaptureOutcome, String> {
    let mut capabilities = match preference {
        BackdropPreference::Auto => Capabilities::new(true, true, true),
        BackdropPreference::Force(tier) => Capabilities::new(
            tier == BackdropTier::DwmSharedVisual,
            tier == BackdropTier::DxgiFallback,
            tier == BackdropTier::WallpaperBlur,
        ),
    };
    let mut tried = Vec::new();
    loop {
        let Some(tier) = choose_tier(preference, capabilities, QualityTier::High) else {
            let details = if tried.is_empty() {
                "no capability was advertised".to_owned()
            } else {
                tried.join(" | ")
            };
            return Err(format!("no backdrop tier succeeded: {details}"));
        };
        log(&format!("capture: trying tier={}", tier.label()));
        let result = match tier {
            BackdropTier::DwmSharedVisual => wgc::capture(gpu, monitor),
            BackdropTier::DxgiFallback => dxgi::capture(gpu, monitor, monitor_rect),
            BackdropTier::WallpaperBlur => wallpaper::capture(
                gpu,
                (
                    monitor_rect.width.max(1) as u32,
                    monitor_rect.height.max(1) as u32,
                ),
            ),
        };
        match result {
            Ok(backdrop) => {
                let line = format!("{}: {}", tier.label(), backdrop.detail);
                log(&format!("capture: success {line}"));
                tried.push(line);
                return Ok(CaptureOutcome { backdrop, tried });
            }
            Err(error) => {
                log(&format!("capture: tier {} failed: {error}", tier.label()));
                tried.push(format!("{}: {error}", tier.label()));
                capabilities = clear(capabilities, tier);
            }
        }
    }
}

fn clear(mut capabilities: Capabilities, tier: BackdropTier) -> Capabilities {
    match tier {
        BackdropTier::DwmSharedVisual => capabilities.dwm_shared_visual = false,
        BackdropTier::DxgiFallback => capabilities.dxgi_fallback = false,
        BackdropTier::WallpaperBlur => capabilities.wallpaper_blur = false,
    }
    capabilities
}
