//! Icon overlay pass. The glass is drawn first by `glass.rs`; this pass blends
//! the premultiplied CPU icon atlas on top with one quad per icon.

use std::mem::size_of;

use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_VIEWPORT, ID3D11BlendState,
    ID3D11Device, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11ShaderResourceView,
};
use windows::core::s;

use shell_domain::DockAction;
use shell_ui::{DockLayout, IconAtlas};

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

struct IconTexture {
    _texture: windows::Win32::Graphics::Direct3D11::ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
}

pub struct OverlayRenderer {
    program: Program,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    blend: ID3D11BlendState,
    icon: Option<IconTexture>,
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
            icon: None,
        })
    }

    /// Upload the CPU icon atlas. Called at startup and whenever the atlas is rebuilt.
    pub fn set_atlas(&mut self, atlas: &IconAtlas) -> Result<(), String> {
        let texture = upload_bgra(&self.device, atlas.width, atlas.height, &atlas.pixels)
            .map_err(|error| format!("icon atlas texture: {error}"))?;
        let mut view = None;
        // SAFETY: The texture was just created on this device.
        unsafe {
            self.device
                .CreateShaderResourceView(&texture, None, Some(&mut view))
        }
        .map_err(|error| format!("icon atlas view: {error}"))?;
        self.icon = Some(IconTexture {
            _texture: texture,
            view: view.ok_or_else(|| "icon atlas view missing".to_owned())?,
        });
        Ok(())
    }

    pub fn draw(
        &self,
        surface: &DCompWindowSurface,
        layout: &DockLayout,
        atlas: &IconAtlas,
        hovered: Option<DockAction>,
    ) -> Result<(), String> {
        let icon = self
            .icon
            .as_ref()
            .ok_or_else(|| "icon atlas not uploaded".to_owned())?;
        let backbuffer = surface.backbuffer()?;
        let mut target: Option<ID3D11RenderTargetView> = None;
        // SAFETY: RTV uses the same composition backbuffer as the glass pass.
        unsafe {
            self.device
                .CreateRenderTargetView(&backbuffer, None, Some(&mut target))
        }
        .map_err(|error| format!("overlay RTV: {error}"))?;
        let target = target.ok_or_else(|| "overlay RTV missing".to_owned())?;
        let canvas = [
            1.0 / layout.canvas.width.max(1) as f32,
            1.0 / layout.canvas.height.max(1) as f32,
            0.0,
            0.0,
        ];
        // SAFETY: Same UI-thread context and device as the glass pass; each
        // icon quad updates the constant buffer then draws four strip vertices.
        unsafe {
            self.context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: layout.canvas.width as f32,
                Height: layout.canvas.height as f32,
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
                .PSSetShaderResources(0, Some(&[Some(icon.view.clone())]));
            for (index, slot) in layout.icons.iter().enumerate() {
                let quad = Quad {
                    dest: [slot.cell.x, slot.cell.y, slot.cell.width, slot.cell.height],
                    uv: atlas.uv_rect(index, hovered == Some(slot.action)),
                    canvas,
                    color: [1.0, 1.0, 1.0, 1.0],
                };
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
            self.context.PSSetShaderResources(0, Some(&[None]));
            self.context.OMSetBlendState(None, None, 0xFFFF_FFFF);
            self.context.OMSetRenderTargets(None, None);
        }
        Ok(())
    }
}
