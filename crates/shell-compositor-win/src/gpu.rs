//! D3D11 device setup, extracted from legacy `platform-windows/src/gpu.rs` at
//! `bd5419d` (the `Gpu::make` feature-level and BGRA setup) and reduced to the
//! single UI-thread ownership this slice needs.

use std::sync::Arc;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext,
};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIAdapter1, IDXGIDevice};
use windows::core::Interface;

struct Inner {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    adapter: IDXGIAdapter,
    adapter_name: String,
}

/// A hardware D3D11 device on the adapter that owns the primary output, with a
/// WARP retry if hardware device creation fails.
#[derive(Clone)]
pub struct Gpu(Arc<Inner>);

impl Gpu {
    pub fn new() -> Option<Self> {
        Self::make(
            D3D_DRIVER_TYPE_HARDWARE,
            &[
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
                D3D_FEATURE_LEVEL_10_0,
            ],
        )
        .or_else(|| {
            Self::make(
                D3D_DRIVER_TYPE_WARP,
                &[
                    D3D_FEATURE_LEVEL_11_0,
                    D3D_FEATURE_LEVEL_10_1,
                    D3D_FEATURE_LEVEL_10_0,
                ],
            )
        })
    }

    fn make(
        kind: windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE,
        levels: &[windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL],
    ) -> Option<Self> {
        let (mut device, mut context) = (None, None);
        // SAFETY: Creates a BGRA-capable D3D11 device owned by this struct. The
        // returned interfaces are released on `Drop` when the last `Gpu` clone ends.
        unsafe {
            D3D11CreateDevice(
                None,
                kind,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .ok()?;
        let device = device?;
        let context = context?;
        let dxgi: IDXGIDevice = device.cast().ok()?;
        // SAFETY: `dxgi` was just obtained from this live device.
        let adapter: IDXGIAdapter = unsafe { dxgi.GetAdapter() }.ok()?;
        let adapter1: IDXGIAdapter1 = adapter.cast().ok()?;
        // SAFETY: The adapter belongs to the live device; the description is copied.
        let desc = unsafe { adapter1.GetDesc1() }.ok()?;
        let end = desc
            .Description
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(desc.Description.len());
        let adapter_name = String::from_utf16_lossy(&desc.Description[..end]);
        Some(Self(Arc::new(Inner {
            device,
            context,
            adapter,
            adapter_name,
        })))
    }

    pub fn device(&self) -> &ID3D11Device {
        &self.0.device
    }

    pub fn context(&self) -> &ID3D11DeviceContext {
        &self.0.context
    }

    pub fn adapter(&self) -> &IDXGIAdapter {
        &self.0.adapter
    }

    pub fn adapter_name(&self) -> &str {
        &self.0.adapter_name
    }
}
