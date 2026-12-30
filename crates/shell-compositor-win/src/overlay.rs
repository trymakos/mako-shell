//! Premultiplied-alpha D3D11 overlay pass for Dock icons, running dots, separator, and glass menus.

use std::mem::size_of;

use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_VIEWPORT, ID3D11BlendState,
    ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11ShaderResourceView,
    ID3D11Texture2D,
};
use windows::core::s;

use shell_ui::{DockScene, DynamicAtlas, IconBitmap, RectF};

use crate::d3d::{Program, compile_source, upload_bgra};
use crate::dcomp::DCompWindowSurface;
use crate::gpu::Gpu;

const HLSL: &str = include_str!("dock_ui.hlsl");

#[repr(C, align(16))]
#[derive(Default)]
struct Quad {
    dest: [f32; 4],
    uv: [f32; 4],
    canvas: [f32; 4],
    color: [f32; 4],
}

/// GPU-resident icon atlas texture owned per Dock surface.
pub struct AtlasTexture {
    _texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
}

pub struct OverlayRenderer {
    program: Program,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    blend: ID3D11BlendState,
}

impl OverlayRenderer {
    pub fn new(gpu: &Gpu) -> Result<Self, String> {
        let device = gpu.device().clone();
        let vertex = compile_source(HLSL, s!("dock_ui.hlsl"), s!("overlay_vertex"), s!("vs_4_0"))
            .map_err(|error| format!("overlay_vertex: {error}"))?;
        let pixel = compile_source(HLSL, s!("dock_ui.hlsl"), s!("overlay_pixel"), s!("ps_4_0"))
            .map_err(|error| format!("overlay_pixel: {error}"))?;
        let program = Program::from_shaders(&device, &vertex, &pixel, size_of::<Quad>() as u32)
            .map_err(|error| format!("overlay program: {error}"))?;
        let mut blend_desc = D3D11_BLEND_DESC::default();
        blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let mut blend = None;
        // SAFETY: Creates a premultiplied-alpha blend state on this device.
        unsafe { device.CreateBlendState(&blend_desc, Some(&mut blend)) }
            .map_err(|error| format!("overlay blend state: {error}"))?;
        Ok(Self {
            program,
            device,
            context: gpu.context().clone(),
            blend: blend.ok_or_else(|| "overlay blend state missing".to_owned())?,
        })
    }

    pub fn upload_atlas(&self, atlas: &DynamicAtlas) -> Result<AtlasTexture, String> {
        self.upload_pixels(atlas.width, atlas.height, &atlas.pixels)
    }

    pub fn upload_bitmap(&self, bmp: &IconBitmap) -> Result<AtlasTexture, String> {
        self.upload_pixels(bmp.width, bmp.height, &bmp.pixels)
    }

    fn upload_pixels(
        &self,
        width: u32,
        height: u32,
        pixels: &[u32],
    ) -> Result<AtlasTexture, String> {
        let texture = upload_bgra(&self.device, width, height, pixels)
            .map_err(|error| format!("overlay texture: {error}"))?;
        let mut view = None;
        // SAFETY: Texture was created on `self.device`.
        unsafe {
            self.device
                .CreateShaderResourceView(&texture, None, Some(&mut view))
        }
        .map_err(|error| format!("overlay SRV: {error}"))?;
        Ok(AtlasTexture {
            _texture: texture,
            view: view.ok_or_else(|| "overlay SRV missing".to_owned())?,
        })
    }

    /// Draws separator hairline, magnified real/fallback icons, and running indicator dots.
    pub fn draw_scene(
        &self,
        surface: &DCompWindowSurface,
        scene: &DockScene,
        atlas: &DynamicAtlas,
        texture: &AtlasTexture,
        dark: bool,
    ) -> Result<(), String> {
        let target = self.rtv(surface)?;
        let canvas = [
            1.0 / scene.canvas.width.max(1) as f32,
            1.0 / scene.canvas.height.max(1) as f32,
            0.0,
            0.0,
        ];
        self.begin_pass(
            &target,
            scene.canvas.width,
            scene.canvas.height,
            &texture.view,
        );

        if let Some(sep) = scene.separator {
            let color = if dark {
                [1.0, 1.0, 1.0, 0.22]
            } else {
                [0.0, 0.0, 0.0, 0.18]
            };
            self.draw_quad(sep, atlas.solid_uv(), canvas, color);
        }

        for (idx, slot) in scene.icons.iter().enumerate() {
            self.draw_quad(slot.rect, atlas.item_uv(idx), canvas, [1.0, 1.0, 1.0, 1.0]);
            if let Some(dot) = slot.dot {
                let color = if dark {
                    if slot.is_focused {
                        [1.0, 1.0, 1.0, 0.95]
                    } else {
                        [1.0, 1.0, 1.0, 0.60]
                    }
                } else if slot.is_focused {
                    [0.08, 0.09, 0.12, 0.88]
                } else {
                    [0.08, 0.09, 0.12, 0.50]
                };
                self.draw_quad(dot, atlas.dot_uv(), canvas, color);
            }
        }

        self.end_pass();
        Ok(())
    }

    /// Blends a full-canvas premultiplied bitmap over the glass pass (used for Liquid Glass menus).
    pub fn draw_bitmap(
        &self,
        surface: &DCompWindowSurface,
        bitmap: &IconBitmap,
    ) -> Result<(), String> {
        let texture = self.upload_bitmap(bitmap)?;
        let target = self.rtv(surface)?;
        let canvas = [
            1.0 / bitmap.width.max(1) as f32,
            1.0 / bitmap.height.max(1) as f32,
            0.0,
            0.0,
        ];
        self.begin_pass(&target, bitmap.width, bitmap.height, &texture.view);
        self.draw_quad(
            RectF::new(0.0, 0.0, bitmap.width as f32, bitmap.height as f32),
            [0.0, 0.0, 1.0, 1.0],
            canvas,
            [1.0, 1.0, 1.0, 1.0],
        );
        self.end_pass();
        Ok(())
    }

    fn rtv(&self, surface: &DCompWindowSurface) -> Result<ID3D11RenderTargetView, String> {
        let backbuffer = surface.backbuffer()?;
        let mut target: Option<ID3D11RenderTargetView> = None;
        // SAFETY: RTV uses the same composition backbuffer as the glass pass.
        unsafe {
            self.device
                .CreateRenderTargetView(&backbuffer, None, Some(&mut target))
        }
        .map_err(|error| format!("overlay RTV: {error}"))?;
        target.ok_or_else(|| "overlay RTV missing".to_owned())
    }

    fn begin_pass(
        &self,
        target: &ID3D11RenderTargetView,
        width: u32,
        height: u32,
        srv: &ID3D11ShaderResourceView,
    ) {
        // SAFETY: Immediate context is UI-thread owned; all bindings are cleared in `end_pass`.
        unsafe {
            self.context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: width as f32,
                Height: height as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            self.context
                .OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            self.context
                .OMSetBlendState(Some(&self.blend), None, 0xFFFF_FFFF);
            self.context
                .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.context.VSSetShader(&self.program.vertex, None);
            self.context.PSSetShader(&self.program.pixel, None);
            self.context
                .VSSetConstantBuffers(0, Some(&[Some(self.program.constants.clone())]));
            self.context
                .PSSetConstantBuffers(0, Some(&[Some(self.program.constants.clone())]));
            self.context
                .PSSetSamplers(0, Some(&[Some(self.program.sampler.clone())]));
            self.context
                .PSSetShaderResources(0, Some(&[Some(srv.clone())]));
        }
    }

    fn draw_quad(&self, dest: RectF, uv: [f32; 4], canvas: [f32; 4], color: [f32; 4]) {
        let quad = Quad {
            dest: [dest.x, dest.y, dest.width, dest.height],
            uv,
            canvas,
            color,
        };
        // SAFETY: Copies constant data synchronously before drawing the 4-vertex strip.
        unsafe {
            self.context.UpdateSubresource(
                &self.program.constants,
                0,
                None,
                std::ptr::from_ref(&quad).cast(),
                0,
                0,
            );
            self.context.Draw(4, 0);
        }
    }

    fn end_pass(&self) {
        // SAFETY: Releases SRV, blend state, and RTV references.
        unsafe {
            self.context.PSSetShaderResources(0, Some(&[None]));
            self.context.OMSetBlendState(None, None, 0xFFFF_FFFF);
            self.context.OMSetRenderTargets(None, None);
        }
    }
}
