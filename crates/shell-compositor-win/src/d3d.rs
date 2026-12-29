//! Small D3D11 helpers extracted from legacy `platform-windows/src/dock_glass.rs`
//! and `glass_blur.rs` at `bd5419d`: `Program`, `Texture`, shader compilation
//! and blob access. They keep the legacy HLSL entry points and constant-buffer
//! conventions unchanged.

use std::ffi::c_void;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D::Fxc::{
    D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile, D3DCreateBlob,
};
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC,
    D3D11_COMPARISON_NEVER, D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT, D3D11_SAMPLER_DESC,
    D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    ID3D11Buffer, ID3D11Device, ID3D11PixelShader, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::core::{Error, PCSTR, Result};

pub fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: The slice is borrowed from the live compiler-owned blob.
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
}

/// Shaders compiled with the crate by `build.rs`: name, entry, profile and code.
static COMPILED: &[(&str, &str, &str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/shaders.rs"));

fn compiled_code(name: PCSTR, entry: PCSTR, profile: PCSTR) -> Option<&'static [u8]> {
    // SAFETY: Every caller passes static C strings for the three lookups.
    let asked = unsafe {
        [
            name.to_string().ok()?,
            entry.to_string().ok()?,
            profile.to_string().ok()?,
        ]
    };
    COMPILED
        .iter()
        .find(|(name, entry, profile, _)| asked == [*name, *entry, *profile])
        .map(|&(.., code)| code)
}

/// Compile one HLSL entry point at startup. The returned blob owns its code.
pub fn compile_source(source: &str, name: PCSTR, entry: PCSTR, profile: PCSTR) -> Result<ID3DBlob> {
    if let Some(code) = compiled_code(name, entry, profile) {
        // SAFETY: The new blob is exactly as long as the copied precompiled code.
        unsafe {
            let blob = D3DCreateBlob(code.len())?;
            std::ptr::copy_nonoverlapping(
                code.as_ptr(),
                blob.GetBufferPointer().cast(),
                code.len(),
            );
            return Ok(blob);
        }
    }
    let (mut program, mut diagnostics) = (None, None);
    // SAFETY: `source` is live for the call, the C strings are static and the
    // out-pointers are owned locals. `D3DCompile` copies the code into its blob.
    let result = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            name,
            None,
            None,
            entry,
            profile,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut program,
            Some(&mut diagnostics),
        )
    };
    if let Err(error) = result {
        if let Some(blob) = diagnostics {
            return Err(Error::new(
                error.code(),
                String::from_utf8_lossy(blob_bytes(&blob)),
            ));
        }
        return Err(error);
    }
    program.ok_or_else(|| E_FAIL.into())
}

pub struct Texture {
    pub texture: ID3D11Texture2D,
    pub view: ID3D11ShaderResourceView,
}

impl Texture {
    pub fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self> {
        Self::with_format(device, width, height, DXGI_FORMAT_B8G8R8A8_UNORM, 0)
    }

    pub fn with_format(
        device: &ID3D11Device,
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
        extra_bind: i32,
    ) -> Result<Self> {
        let texture = empty_texture(device, width, height, format, extra_bind)?;
        let mut view = None;
        // SAFETY: The texture was created just above on this device.
        unsafe { device.CreateShaderResourceView(&texture, None, Some(&mut view))? };
        Ok(Self {
            texture,
            view: view.ok_or_else(|| Error::from(E_FAIL))?,
        })
    }
}

pub fn empty_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    format: DXGI_FORMAT,
    extra_bind: i32,
) -> Result<ID3D11Texture2D> {
    let mut texture = None;
    // SAFETY: Creates a default-usage texture owned by the caller.
    unsafe {
        device.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Width: width.max(1),
                Height: height.max(1),
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | extra_bind) as u32,
                ..Default::default()
            },
            None,
            Some(&mut texture),
        )?;
    }
    texture.ok_or_else(|| Error::from(E_FAIL))
}

pub fn create_srv(
    device: &ID3D11Device,
    texture: &ID3D11Texture2D,
) -> Result<ID3D11ShaderResourceView> {
    let mut view = None;
    // SAFETY: The caller keeps `texture` alive and on this device.
    unsafe { device.CreateShaderResourceView(texture, None, Some(&mut view))? };
    view.ok_or_else(|| Error::from(E_FAIL))
}

pub fn upload_bgra(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    pixels: &[u32],
) -> Result<ID3D11Texture2D> {
    if pixels.len() < (width as usize).saturating_mul(height as usize) {
        return Err(Error::from(E_FAIL));
    }
    let mut texture = None;
    let data = D3D11_SUBRESOURCE_DATA {
        pSysMem: pixels.as_ptr().cast::<c_void>(),
        SysMemPitch: width * 4,
        SysMemSlicePitch: 0,
    };
    // SAFETY: The source buffer is valid for the duration of the copy; D3D11
    // copies the initial data before `CreateTexture2D` returns.
    unsafe {
        device.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Width: width.max(1),
                Height: height.max(1),
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            },
            Some(&data),
            Some(&mut texture),
        )?;
    }
    texture.ok_or_else(|| Error::from(E_FAIL))
}

pub fn upload_rgba(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> Result<ID3D11Texture2D> {
    let needed = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if pixels.len() < needed {
        return Err(Error::from(E_FAIL));
    }
    let mut texture = None;
    let data = D3D11_SUBRESOURCE_DATA {
        pSysMem: pixels.as_ptr().cast::<c_void>(),
        SysMemPitch: width * 4,
        SysMemSlicePitch: 0,
    };
    // SAFETY: The source buffer is valid through the call; D3D11 copies it.
    unsafe {
        device.CreateTexture2D(
            &D3D11_TEXTURE2D_DESC {
                Width: width.max(1),
                Height: height.max(1),
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                ..Default::default()
            },
            Some(&data),
            Some(&mut texture),
        )?;
    }
    texture.ok_or_else(|| Error::from(E_FAIL))
}

pub struct Program {
    pub vertex: ID3D11VertexShader,
    pub pixel: ID3D11PixelShader,
    pub sampler: ID3D11SamplerState,
    pub constants: ID3D11Buffer,
}

impl Program {
    pub fn from_shaders(
        device: &ID3D11Device,
        vertex: &ID3DBlob,
        pixel: &ID3DBlob,
        constant_bytes: u32,
    ) -> Result<Self> {
        let (mut vertex_shader, mut pixel_shader, mut sampler, mut constants) =
            (None, None, None, None);
        // SAFETY: The compiled blobs remain alive through shader creation; the
        // sampler and constant-buffer descriptors follow the legacy defaults.
        unsafe {
            device.CreateVertexShader(blob_bytes(vertex), None, Some(&mut vertex_shader))?;
            device.CreatePixelShader(blob_bytes(pixel), None, Some(&mut pixel_shader))?;
            device.CreateSamplerState(
                &D3D11_SAMPLER_DESC {
                    Filter: D3D11_FILTER_MIN_MAG_LINEAR_MIP_POINT,
                    AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                    AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                    ComparisonFunc: D3D11_COMPARISON_NEVER,
                    MaxAnisotropy: 1,
                    MaxLOD: 0.0,
                    ..Default::default()
                },
                Some(&mut sampler),
            )?;
            device.CreateBuffer(
                &D3D11_BUFFER_DESC {
                    ByteWidth: constant_bytes,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                },
                None,
                Some(&mut constants),
            )?;
        }
        Ok(Self {
            vertex: vertex_shader.ok_or_else(|| Error::from(E_FAIL))?,
            pixel: pixel_shader.ok_or_else(|| Error::from(E_FAIL))?,
            sampler: sampler.ok_or_else(|| Error::from(E_FAIL))?,
            constants: constants.ok_or_else(|| Error::from(E_FAIL))?,
        })
    }
}
