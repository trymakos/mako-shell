//! Dock & Liquid Glass menu shader pass (`dock_glass.hlsl` verbatim from legacy `bd5419d`).

use std::mem::size_of;

use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_VIEWPORT, ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView,
    ID3D11ShaderResourceView,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R16G16_FLOAT;
use windows::core::s;

use shell_ui::{DockScene, GlassMenuLayout, PixelSize, RectF, ScreenRect};

use crate::d3d::{Program, Texture, compile_source};
use crate::dcomp::DCompWindowSurface;
use crate::gpu::Gpu;

const HLSL: &str = include_str!("dock_glass.hlsl");
/// Default Dock blur from the legacy theme (`DockTheme::dock_blur_dips`).
pub const BLUR_DIPS: f32 = 4.0;

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct Constants {
    pill: [f32; 4],
    geometry: [f32; 4],
    optics: [f32; 4],
    lighting: [f32; 4],
    tint: [f32; 4],
    crop: [f32; 4],
    sampling: [f32; 4],
    hover: [f32; 4],
    cursor: [f32; 4],
    appearance: [f32; 4],
    material: [f32; 4],
    frost: [f32; 4],
    pour_body: [f32; 4],
    pour_neck: [f32; 4],
    pour_fx: [f32; 4],
    dock_edge: [f32; 4],
}

/// The captured backdrop a glass pass reads.
pub struct GlassBackdrop<'a> {
    pub desktop: &'a ID3D11ShaderResourceView,
    pub blurred: &'a ID3D11ShaderResourceView,
    /// Mapping from monitor pixels to the quarter-resolution blur texture.
    pub blurred_scale: [f32; 2],
}

pub struct GlassRenderer {
    program: Program,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    dummy_foreground: Texture,
    dummy_luminance: Texture,
}

impl GlassRenderer {
    pub fn new(gpu: &Gpu) -> Result<Self, String> {
        let device = gpu.device().clone();
        let vertex = compile_source(HLSL, s!("dock_glass.hlsl"), s!("dock_vertex"), s!("vs_4_0"))
            .map_err(|error| format!("dock_vertex: {error}"))?;
        let pixel = compile_source(HLSL, s!("dock_glass.hlsl"), s!("dock_pixel"), s!("ps_4_0"))
            .map_err(|error| format!("dock_pixel: {error}"))?;
        let program =
            Program::from_shaders(&device, &vertex, &pixel, size_of::<Constants>() as u32)
                .map_err(|error| format!("glass program: {error}"))?;
        let dummy_foreground =
            Texture::new(&device, 1, 1).map_err(|error| format!("dummy foreground: {error}"))?;
        let dummy_luminance = Texture::with_format(&device, 1, 1, DXGI_FORMAT_R16G16_FLOAT, 0)
            .map_err(|error| format!("dummy luminance: {error}"))?;
        Ok(Self {
            program,
            device,
            context: gpu.context().clone(),
            dummy_foreground,
            dummy_luminance,
        })
    }

    /// Draws the live Dock glass pill into `surface`.
    pub fn draw_scene(
        &self,
        surface: &mut DCompWindowSurface,
        scene: &DockScene,
        dark: bool,
        backdrop: &GlassBackdrop<'_>,
    ) -> Result<(), String> {
        self.draw_pill(
            surface,
            scene.canvas,
            scene.monitor,
            scene.window,
            scene.pill,
            scene.pill.height * 0.5 * 0.77,
            scene.scale,
            dark,
            backdrop,
        )
    }

    /// Draws a floating Liquid Glass context menu capsule using the exact same Dock shader.
    pub fn draw_menu(
        &self,
        surface: &mut DCompWindowSurface,
        layout: &GlassMenuLayout,
        dark: bool,
        backdrop: &GlassBackdrop<'_>,
    ) -> Result<(), String> {
        self.draw_pill(
            surface,
            layout.canvas,
            layout.monitor,
            layout.window,
            layout.pill,
            layout.corner_radius,
            layout.scale,
            dark,
            backdrop,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_pill(
        &self,
        surface: &mut DCompWindowSurface,
        canvas: PixelSize,
        monitor: ScreenRect,
        window: ScreenRect,
        pill: RectF,
        corner_radius: f32,
        scale: f32,
        dark: bool,
        backdrop: &GlassBackdrop<'_>,
    ) -> Result<(), String> {
        let (width, height) = (canvas.width, canvas.height);
        if !surface.resize_if_needed(width, height) {
            return Err("swap-chain ResizeBuffers failed".to_owned());
        }
        let backbuffer = surface.backbuffer()?;
        let mut target: Option<ID3D11RenderTargetView> = None;
        // SAFETY: RTV uses the format of the premultiplied composition swap chain.
        unsafe {
            self.device
                .CreateRenderTargetView(&backbuffer, None, Some(&mut target))
        }
        .map_err(|error| format!("glass RTV: {error}"))?;
        let target = target.ok_or_else(|| "glass RTV missing".to_owned())?;

        let mut constants = constants_for(pill, corner_radius, scale, dark, backdrop.blurred_scale);
        constants.crop = [
            (monitor.x - window.x) as f32,
            (monitor.y - window.y) as f32,
            monitor.width.max(1) as f32,
            monitor.height.max(1) as f32,
        ];
        constants.sampling = [
            1.0 / monitor.width.max(1) as f32,
            1.0 / monitor.height.max(1) as f32,
            0.0,
            1.0,
        ];

        // SAFETY: The UI thread owns this immediate context and resources.
        unsafe {
            self.context.UpdateSubresource(
                &self.program.constants,
                0,
                None,
                std::ptr::from_ref(&constants).cast(),
                0,
                0,
            );
            self.context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: width as f32,
                Height: height as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            self.context.OMSetRenderTargets(Some(&[Some(target)]), None);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            self.context.VSSetShader(&self.program.vertex, None);
            self.context.PSSetShader(&self.program.pixel, None);
            self.context
                .PSSetConstantBuffers(0, Some(&[Some(self.program.constants.clone())]));
            self.context
                .PSSetSamplers(0, Some(&[Some(self.program.sampler.clone())]));
            let views = [
                Some(backdrop.desktop.clone()),
                Some(self.dummy_foreground.view.clone()),
                Some(self.dummy_luminance.view.clone()),
                Some(backdrop.blurred.clone()),
            ];
            self.context.PSSetShaderResources(0, Some(&views));
            self.context.Draw(3, 0);
            self.context
                .PSSetShaderResources(0, Some(&[None, None, None, None]));
        }
        Ok(())
    }
}

fn constants_for(
    pill: RectF,
    corner_radius: f32,
    scale: f32,
    dark: bool,
    blurred_scale: [f32; 2],
) -> Constants {
    let level = if dark { 0.055 } else { 0.12 };
    let tint = if dark {
        [0.055, 0.055, 0.055, 0.0]
    } else {
        [0.97, 0.97, 0.97, 0.045]
    };
    Constants {
        pill: [
            pill.x + pill.width * 0.5,
            pill.y + pill.height * 0.5,
            pill.width * 0.5,
            pill.height * 0.5,
        ],
        geometry: [corner_radius, 1.0, scale, 60.0 * scale],
        optics: [1.52, 0.18, BLUR_DIPS * scale, level],
        lighting: [-0.60, -0.80, 0.34 * 2.75, 0.0],
        tint,
        crop: [0.0; 4],
        sampling: [0.0, 0.0, 0.0, 1.0],
        hover: [0.0; 4],
        cursor: [0.0; 4],
        appearance: [f32::from(u8::from(dark)), 0.0, 1.0, 0.55],
        material: [20.0, 1.0, 0.0, 0.0],
        frost: [1.0, BLUR_DIPS * scale, blurred_scale[0], blurred_scale[1]],
        pour_body: [0.0; 4],
        pour_neck: [0.0; 4],
        pour_fx: [0.0; 4],
        dock_edge: [1.0, 1.0, 1.0, 1.0],
    }
}
