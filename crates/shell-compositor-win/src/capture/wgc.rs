//! DwmSharedVisual capture through Windows.Graphics.Capture (DWM monitor
//! composition). This is the preferred tier.
//!
//! The legacy implementation keeps a long-lived WGC worker with DWM-private
//! shared-visual exclusion for continuous frames. This slice captures the
//! monitor once, *before the Dock is shown*, so the Dock can stay `WDA_NONE`
//! and never captures itself. The frame is copied to an owned SRV texture and
//! the WGC session is closed before returning.

use std::time::{Duration, Instant};

use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::RoGetActivationFactory;
use windows::core::{HSTRING, Interface};

use super::Backdrop;
use crate::d3d::{create_srv, empty_texture};
use crate::gpu::Gpu;
use shell_domain::BackdropTier;

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(3);

struct WgcSession {
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
}

impl Drop for WgcSession {
    fn drop(&mut self) {
        // These are the live session and pool created below; closing stops new
        // frames and returns the pool to the OS before the device is released.
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

pub fn capture(gpu: &Gpu, monitor: HMONITOR) -> Result<Backdrop, String> {
    let supported =
        GraphicsCaptureSession::IsSupported().map_err(|error| format!("IsSupported: {error}"))?;
    if !supported {
        return Err("Windows.Graphics.Capture is not supported".to_owned());
    }
    // SAFETY: `RoGetActivationFactory` activates the built-in WinRT
    // GraphicsCaptureItem class; the returned interop interface is used only
    // with a valid HMONITOR on this thread.
    let interop: IGraphicsCaptureItemInterop = unsafe {
        RoGetActivationFactory::<IGraphicsCaptureItemInterop>(&HSTRING::from(
            "Windows.Graphics.Capture.GraphicsCaptureItem",
        ))
    }
    .map_err(|error| format!("capture item factory: {error}"))?;
    // SAFETY: The HMONITOR comes from GetMonitorInfo/MonitorFromWindow in the host.
    let item: GraphicsCaptureItem = unsafe { interop.CreateForMonitor(monitor) }
        .map_err(|error| format!("CreateForMonitor: {error}"))?;
    let size = item.Size().map_err(|error| format!("item.Size: {error}"))?;
    if size.Width <= 0 || size.Height <= 0 {
        return Err(format!("empty capture item {}x{}", size.Width, size.Height));
    }
    let width = size.Width as u32;
    let height = size.Height as u32;
    let dxgi: windows::Win32::Graphics::Dxgi::IDXGIDevice = gpu
        .device()
        .cast()
        .map_err(|error| format!("device to IDXGIDevice: {error}"))?;
    // SAFETY: Creates the WinRT wrapper around our live D3D11 device.
    let winrt_device: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
        .map_err(|error| format!("CreateDirect3D11DeviceFromDXGIDevice: {error}"))?
        .cast()
        .map_err(|error| format!("IDirect3DDevice cast: {error}"))?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
        &winrt_device,
        DirectXPixelFormat::B8G8R8A8UIntNormalized,
        2,
        size,
    )
    .map_err(|error| format!("CreateFreeThreaded: {error}"))?;
    let session = pool
        .CreateCaptureSession(&item)
        .map_err(|error| format!("CreateCaptureSession: {error}"))?;
    let _ = session.SetIsCursorCaptureEnabled(false);
    if let Err(error) = session.SetIsBorderRequired(false) {
        return Err(format!("could not hide capture border: {error}"));
    }
    let guard = WgcSession { session, pool };
    guard
        .session
        .StartCapture()
        .map_err(|error| format!("StartCapture: {error}"))?;
    let deadline = Instant::now() + CAPTURE_TIMEOUT;
    let frame = loop {
        match guard.pool.TryGetNextFrame() {
            Ok(frame) => break frame,
            Err(error) => {
                if Instant::now() >= deadline {
                    return Err(format!("no frame within 3s: {error}"));
                }
                std::thread::sleep(Duration::from_millis(8));
            }
        }
    };
    let surface = frame
        .Surface()
        .map_err(|error| format!("frame.Surface: {error}"))?;
    let access: IDirect3DDxgiInterfaceAccess = surface
        .cast()
        .map_err(|error| format!("IDirect3DDxgiInterfaceAccess: {error}"))?;
    // SAFETY: The access interface returns the frame's D3D11 texture, valid
    // while `frame` is alive.
    let source: ID3D11Texture2D = unsafe { access.GetInterface::<ID3D11Texture2D>() }
        .map_err(|error| format!("frame texture: {error}"))?;
    let mut source_desc = windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `source_desc` is a valid local out-pointer for the live texture.
    unsafe { source.GetDesc(&mut source_desc) };
    let copy_w = width.min(source_desc.Width);
    let copy_h = height.min(source_desc.Height);
    let destination = empty_texture(gpu.device(), width, height, DXGI_FORMAT_B8G8R8A8_UNORM, 0)
        .map_err(|error| format!("capture texture: {error}"))?;
    let region = D3D11_BOX {
        left: 0,
        top: 0,
        right: copy_w,
        bottom: copy_h,
        front: 0,
        back: 1,
    };
    // SAFETY: Both textures are on `gpu`'s device and live through the call;
    // the source region is clamped to both dimensions.
    unsafe {
        gpu.context()
            .CopySubresourceRegion(&destination, 0, 0, 0, 0, &source, 0, Some(&region));
    }
    // SAFETY: Closing the frame returns it to the pool before the session/pool drop.
    let _ = frame.Close();
    drop(guard);
    let srv =
        create_srv(gpu.device(), &destination).map_err(|error| format!("capture SRV: {error}"))?;
    Ok(Backdrop {
        tier: BackdropTier::DwmSharedVisual,
        _texture: destination,
        srv,
        size: (width, height),
        detail: format!("WGC monitor {width}x{height}, border disabled, cursor excluded"),
    })
}
