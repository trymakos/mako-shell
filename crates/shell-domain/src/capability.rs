use mako_core::{BackdropTier, Capabilities, QualityTier};

/// A CLI/test override for the backdrop tier. Normal operation uses `Auto`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackdropPreference {
    /// Follow the SDK capability order: DwmSharedVisual -> DxgiFallback -> WallpaperBlur.
    #[default]
    Auto,
    Force(BackdropTier),
}

impl BackdropPreference {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "dwm" | "dwm_shared_visual" | "dwm-shared-visual" => {
                Some(Self::Force(BackdropTier::DwmSharedVisual))
            }
            "dxgi" | "dxgi_fallback" | "dxgi-fallback" => {
                Some(Self::Force(BackdropTier::DxgiFallback))
            }
            "wallpaper" | "wallpaper_blur" | "wallpaper-blur" => {
                Some(Self::Force(BackdropTier::WallpaperBlur))
            }
            _ => None,
        }
    }
}

/// Choose a backdrop tier from probed capabilities, applying the B5 policy.
///
/// For `Auto`, this delegates directly to [`Capabilities::select_backdrop`].
/// For an explicit override, the same policy runs with only the requested
/// capability advertised, so `Lite` still refuses GPU capture.
pub fn choose_tier(
    preference: BackdropPreference,
    available: Capabilities,
    quality: QualityTier,
) -> Option<BackdropTier> {
    match preference {
        BackdropPreference::Auto => available.select_backdrop(quality),
        BackdropPreference::Force(tier) => {
            if !available.supports(tier) {
                return None;
            }
            let only = Capabilities::new(
                tier == BackdropTier::DwmSharedVisual,
                tier == BackdropTier::DxgiFallback,
                tier == BackdropTier::WallpaperBlur,
            );
            only.select_backdrop(quality)
                .filter(|chosen| *chosen == tier)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Capabilities = Capabilities::new(true, true, true);

    #[test]
    fn auto_uses_the_sdk_fallback_order() {
        assert_eq!(
            choose_tier(BackdropPreference::Auto, ALL, QualityTier::High),
            Some(BackdropTier::DwmSharedVisual)
        );
        assert_eq!(
            choose_tier(
                BackdropPreference::Auto,
                Capabilities::new(false, true, true),
                QualityTier::High
            ),
            Some(BackdropTier::DxgiFallback)
        );
        assert_eq!(
            choose_tier(
                BackdropPreference::Auto,
                Capabilities::new(false, false, true),
                QualityTier::Balanced
            ),
            Some(BackdropTier::WallpaperBlur)
        );
        assert_eq!(
            choose_tier(
                BackdropPreference::Auto,
                Capabilities::NONE,
                QualityTier::High
            ),
            None
        );
    }

    #[test]
    fn forced_tier_must_be_probed_and_respects_lite() {
        assert_eq!(
            choose_tier(
                BackdropPreference::Force(BackdropTier::DxgiFallback),
                ALL,
                QualityTier::High
            ),
            Some(BackdropTier::DxgiFallback)
        );
        assert_eq!(
            choose_tier(
                BackdropPreference::Force(BackdropTier::DxgiFallback),
                Capabilities::new(true, false, true),
                QualityTier::High
            ),
            None
        );
        assert_eq!(
            choose_tier(
                BackdropPreference::Force(BackdropTier::DwmSharedVisual),
                ALL,
                QualityTier::Lite
            ),
            None
        );
    }

    #[test]
    fn preference_parsing_accepts_diagnostic_aliases() {
        assert_eq!(
            BackdropPreference::parse("dxgi"),
            Some(BackdropPreference::Force(BackdropTier::DxgiFallback))
        );
        assert_eq!(
            BackdropPreference::parse("wallpaper_blur"),
            Some(BackdropPreference::Force(BackdropTier::WallpaperBlur))
        );
        assert_eq!(
            BackdropPreference::parse("auto"),
            Some(BackdropPreference::Auto)
        );
        assert_eq!(BackdropPreference::parse("magic"), None);
    }
}
