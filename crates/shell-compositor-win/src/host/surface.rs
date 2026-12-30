//! One per-monitor Dock surface: window, DComp swap chain, blurred backdrop, springs, and atlas.

use std::collections::HashMap;

use shell_domain::{BackdropPreference, DisplayRect, DockItem, DockVisibility, MonitorSpec};
use shell_ui::{
    DockAnimator, DockScene, DynamicAtlas, IconBitmap, ScreenRect, build_dynamic_atlas,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};

use crate::auto_hide::EdgeTriggerWindow;
use crate::blur::{Backdrop as BlurSource, GlassBlur};
use crate::capture::{self, Backdrop};
use crate::dcomp::{DCompContext, DCompWindowSurface};
use crate::glass::{BLUR_DIPS, GlassBackdrop, GlassRenderer};
use crate::gpu::Gpu;
use crate::logging::log;
use crate::overlay::{AtlasTexture, OverlayRenderer};

use super::context::{self, WindowContext};

pub(crate) fn to_ui_rect(r: DisplayRect) -> ScreenRect {
    ScreenRect::new(r.x, r.y, r.width, r.height)
}

/// Complete live Dock instance bound to a single physical monitor.
pub(crate) struct DockSurface {
    pub monitor_handle: HMONITOR,
    pub spec: MonitorSpec,
    pub hwnd: HWND,
    pub ctx: Box<WindowContext>,
    pub surface: DCompWindowSurface,
    pub backdrop: Backdrop,
    pub blur: GlassBlur,
    pub blurred: ID3D11ShaderResourceView,
    pub animator: DockAnimator,
    pub visibility: DockVisibility,
    pub edge_trigger: EdgeTriggerWindow,
    pub atlas: DynamicAtlas,
    pub atlas_tex: AtlasTexture,
    pub scene: DockScene,
    blur_turn: u32,
}

impl DockSurface {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        gpu: &Gpu,
        dcomp: &DCompContext,
        overlay: &OverlayRenderer,
        monitor_handle: HMONITOR,
        spec: MonitorSpec,
        items: &[DockItem],
        os_icons: &HashMap<String, IconBitmap>,
        tier: BackdropPreference,
        dark: bool,
        magnification: bool,
        notify_hwnd_override: Option<HWND>,
        surface_index: usize,
    ) -> Result<(Self, Vec<String>), String> {
        let hwnd = context::create_window()?;
        let animator = DockAnimator::new(magnification);
        let mon_rect = to_ui_rect(spec.monitor);
        let work_rect = to_ui_rect(spec.work);
        let scene = animator.compute_scene(items, spec.dpi, mon_rect, work_rect, dark);
        context::set_position(hwnd, &scene)?;
        let surface = dcomp
            .create_surface(hwnd, scene.canvas.width, scene.canvas.height)
            .ok_or_else(|| "DirectComposition surface creation failed".to_owned())?;
        let outcome = capture::capture_backdrop(gpu, monitor_handle, mon_rect, tier)?;
        let mut blur = GlassBlur::new(gpu.device(), outcome.backdrop.size)
            .map_err(|e| format!("glass blur setup: {e}"))?;
        let blurred = blur.of(
            gpu.context(),
            &BlurSource {
                view: &outcome.backdrop.srv,
                size: outcome.backdrop.size,
                used: outcome.backdrop.size,
                turn: 1,
            },
            BLUR_DIPS * scene.scale,
        );
        let atlas = build_dynamic_atlas(items, os_icons, dark, scene.scale);
        let atlas_tex = overlay.upload_atlas(&atlas)?;
        let mut ctx = Box::new(WindowContext::new(scene.clone()));
        context::install_context(hwnd, ctx.as_mut() as *mut WindowContext);
        let notify_hwnd = notify_hwnd_override.unwrap_or(hwnd);
        let edge_trigger = EdgeTriggerWindow::new(notify_hwnd, surface_index)?;

        Ok((
            Self {
                monitor_handle,
                spec,
                hwnd,
                ctx,
                surface,
                backdrop: outcome.backdrop,
                blur,
                blurred,
                animator,
                visibility: DockVisibility::new(),
                edge_trigger,
                atlas,
                atlas_tex,
                scene,
                blur_turn: 1,
            },
            outcome.tried,
        ))
    }

    pub(crate) fn glass_backdrop(&self) -> GlassBackdrop<'_> {
        GlassBackdrop {
            desktop: &self.backdrop.srv,
            blurred: &self.blurred,
            blurred_scale: [
                1.0 / self.scene.monitor.width.max(1) as f32,
                1.0 / self.scene.monitor.height.max(1) as f32,
            ],
        }
    }

    pub(crate) fn rebuild_atlas(
        &mut self,
        overlay: &OverlayRenderer,
        items: &[DockItem],
        os_icons: &HashMap<String, IconBitmap>,
        dark: bool,
    ) -> Result<(), String> {
        let atlas = build_dynamic_atlas(items, os_icons, dark, self.scene.scale);
        let tex = overlay.upload_atlas(&atlas)?;
        self.atlas = atlas;
        self.atlas_tex = tex;
        Ok(())
    }

    pub(crate) fn recompute_scene(&mut self, items: &[DockItem], dark: bool) -> Result<(), String> {
        let prev_win = self.scene.window;
        let next = self.animator.compute_scene(
            items,
            self.spec.dpi,
            to_ui_rect(self.spec.monitor),
            to_ui_rect(self.spec.work),
            dark,
        );
        if next.window != prev_win {
            context::set_position(self.hwnd, &next)?;
        }
        self.ctx.set_scene(next.clone());
        self.scene = next;
        Ok(())
    }

    pub(crate) fn render(
        &mut self,
        glass: &GlassRenderer,
        overlay: &OverlayRenderer,
        dark: bool,
    ) -> Result<(), String> {
        let blurred_scale = [
            1.0 / self.scene.monitor.width.max(1) as f32,
            1.0 / self.scene.monitor.height.max(1) as f32,
        ];
        let backdrop = GlassBackdrop {
            desktop: &self.backdrop.srv,
            blurred: &self.blurred,
            blurred_scale,
        };
        glass.draw_scene(&mut self.surface, &self.scene, dark, &backdrop)?;
        overlay.draw_scene(
            &self.surface,
            &self.scene,
            &self.atlas,
            &self.atlas_tex,
            dark,
        )?;
        self.surface
            .present(1)
            .map_err(|e| format!("swap-chain Present: {e}"))
    }

    /// Re-captures this monitor's desktop backdrop while transiently excluding our Dock window.
    pub(crate) fn recapture(&mut self, gpu: &Gpu, tier: BackdropPreference) -> Result<(), String> {
        // SAFETY: Transiently excludes the Dock during snapshot and immediately restores `WDA_NONE`.
        let excluded =
            unsafe { SetWindowDisplayAffinity(self.hwnd, WDA_EXCLUDEFROMCAPTURE) }.is_ok();
        let outcome = capture::capture_backdrop(
            gpu,
            self.monitor_handle,
            to_ui_rect(self.spec.monitor),
            tier,
        );
        if excluded {
            // SAFETY: Restores resting `WDA_NONE` affinity.
            let _ = unsafe { SetWindowDisplayAffinity(self.hwnd, WDA_NONE) };
        }
        let outcome = outcome?;
        if outcome.backdrop.size != self.backdrop.size {
            self.blur = GlassBlur::new(gpu.device(), outcome.backdrop.size)
                .map_err(|e| format!("glass blur rebuild: {e}"))?;
        }
        self.blur_turn += 1;
        self.blurred = self.blur.of(
            gpu.context(),
            &BlurSource {
                view: &outcome.backdrop.srv,
                size: outcome.backdrop.size,
                used: outcome.backdrop.size,
                turn: self.blur_turn,
            },
            BLUR_DIPS * self.scene.scale,
        );
        self.backdrop = outcome.backdrop;
        log(&format!(
            "recapture[{}]: tier={} size={}x{}",
            self.spec.id,
            self.backdrop.tier.label(),
            self.backdrop.size.0,
            self.backdrop.size.1
        ));
        Ok(())
    }

    /// Resting pill bounds in desktop screen pixels (for coverage detection & menu anchor).
    pub(crate) fn rest_pill_screen(&self) -> DisplayRect {
        DisplayRect::new(
            self.scene.window.x + self.scene.rest_pill.x.round() as i32,
            self.scene.window.y + self.scene.rest_pill.y.round() as i32,
            self.scene.rest_pill.width.round() as i32,
            self.scene.rest_pill.height.round() as i32,
        )
    }

    pub(crate) fn destroy(self) {
        context::clear_context(self.hwnd);
        // SAFETY: Destroys this surface's live top-level window cleanly.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
