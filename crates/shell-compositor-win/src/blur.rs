//! Wide, smooth backdrop blur for frosted glass.
//!
//! Extracted from legacy `platform-windows/src/glass_blur.rs` and
//! `glass_blur.hlsl` at `bd5419d`. The blur is done once per captured backdrop
//! (quarter resolution, separable passes), so the idle Dock does no work.

use std::mem::size_of;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_VIEWPORT, ID3D11Device, ID3D11DeviceContext,
    ID3D11RenderTargetView, ID3D11ShaderResourceView,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R16G16B16A16_FLOAT;
use windows::core::{Result, s};

use crate::d3d::{Program, Texture, compile_source};

/// How much smaller than the backdrop the blur runs.
const SHRUNK: u32 = 4;
const DOCK_HLSL: &str = include_str!("dock_glass.hlsl");
const BLUR_HLSL: &str = include_str!("glass_blur.hlsl");

#[repr(C, align(16))]
struct Pass {
    texel: [f32; 4],
    limits: [f32; 4],
}

struct Layer {
    texture: Texture,
    target: ID3D11RenderTargetView,
}

impl Layer {
    fn new(device: &ID3D11Device, size: (u32, u32)) -> Result<Self> {
        let texture = Texture::with_format(
            device,
            size.0,
            size.1,
            DXGI_FORMAT_R16G16B16A16_FLOAT,
            D3D11_BIND_RENDER_TARGET.0,
        )?;
        let mut target = None;
        // SAFETY: The texture was created just above to be drawn on.
        unsafe { device.CreateRenderTargetView(&texture.texture, None, Some(&mut target))? };
        Ok(Self {
            texture,
            target: target.ok_or_else(|| windows::core::Error::from(E_FAIL))?,
        })
    }
}

/// The backdrop to blur: a texture `size` pixels large, of which `used` hold content.
pub struct Backdrop<'a> {
    pub view: &'a ID3D11ShaderResourceView,
    pub size: (u32, u32),
    pub used: (u32, u32),
    pub turn: u32,
}

/// Blurs one captured backdrop once and keeps the result for reuse.
pub struct GlassBlur {
    program: Program,
    size: (u32, u32),
    layers: [Layer; 2],
    done: Option<(u32, f32)>,
}

fn shrunk((w, h): (u32, u32)) -> (u32, u32) {
    (w.div_ceil(SHRUNK), h.div_ceil(SHRUNK))
}

impl GlassBlur {
    pub fn new(device: &ID3D11Device, source: (u32, u32)) -> Result<Self> {
        let vertex = compile_source(
            DOCK_HLSL,
            s!("dock_glass.hlsl"),
            s!("dock_vertex"),
            s!("vs_4_0"),
        )?;
        let pixel = compile_source(BLUR_HLSL, s!("glass_blur.hlsl"), s!("blur"), s!("ps_4_0"))?;
        let size = shrunk(source);
        Ok(Self {
            program: Program::from_shaders(device, &vertex, &pixel, size_of::<Pass>() as u32)?,
            size,
            layers: [Layer::new(device, size)?, Layer::new(device, size)?],
            done: None,
        })
    }

    /// Return `backdrop` blurred by `deviation` pixels. Cached per backdrop turn.
    pub fn of(
        &mut self,
        context: &ID3D11DeviceContext,
        backdrop: &Backdrop<'_>,
        deviation: f32,
    ) -> ID3D11ShaderResourceView {
        if self.done != Some((backdrop.turn, deviation)) {
            self.done = Some((backdrop.turn, deviation));
            let texel = |(w, h): (u32, u32)| [1.0 / w as f32, 1.0 / h as f32];
            let last =
                |[x, y]: [f32; 2], (w, h): (u32, u32)| [(w as f32 - 0.5) * x, (h as f32 - 0.5) * y];
            let (full, small) = (texel(backdrop.size), texel(self.size));
            let area = shrunk(backdrop.used);
            let (from, to) = (last(full, backdrop.used), last(small, area));
            let spread = (deviation / SHRUNK as f32).clamp(0.3, 18.0);
            let shrink = Pass {
                texel: [full[0], full[1], 0.0, 0.0],
                limits: [from[0], from[1], 0.0, 1.0],
            };
            let soften = |step: [f32; 2]| Pass {
                texel: [small[0], small[1], step[0], step[1]],
                limits: [to[0], to[1], spread, 0.0],
            };
            let [a, b] = &self.layers;
            self.draw(context, backdrop.view, a, area, &shrink);
            self.draw(context, &a.texture.view, b, area, &soften([small[0], 0.0]));
            self.draw(context, &b.texture.view, a, area, &soften([0.0, small[1]]));
        }
        self.layers[0].texture.view.clone()
    }

    fn draw(
        &self,
        context: &ID3D11DeviceContext,
        from: &ID3D11ShaderResourceView,
        to: &Layer,
        size: (u32, u32),
        pass: &Pass,
    ) {
        // SAFETY: The UI thread owns this immediate context and every resource
        // on it is from the same device; the state is rebound per pass.
        unsafe {
            context.UpdateSubresource(
                &self.program.constants,
                0,
                None,
                std::ptr::from_ref(pass).cast(),
                0,
                0,
            );
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: size.0 as f32,
                Height: size.1 as f32,
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            context.OMSetRenderTargets(Some(&[Some(to.target.clone())]), None);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            context.VSSetShader(&self.program.vertex, None);
            context.PSSetShader(&self.program.pixel, None);
            context.PSSetConstantBuffers(0, Some(&[Some(self.program.constants.clone())]));
            context.PSSetSamplers(0, Some(&[Some(self.program.sampler.clone())]));
            context.PSSetShaderResources(0, Some(&[Some(from.clone())]));
            context.Draw(3, 0);
            context.PSSetShaderResources(0, Some(&[None]));
            context.OMSetRenderTargets(None, None);
        }
    }
}
