//! DxgiFallback capture through IDXGIOutputDuplication.
//!
//! A one-shot desktop duplication of the monitor behind the Dock. The Dock is
//! still hidden while this runs, so no exclusion flag is needed during capture.
//! The output is matched by HMONITOR/desktop rectangle; rotated outputs are
//! refused so Auto falls through to WallpaperBlur rather than showing a
//! wrongly-oriented backdrop.

use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter1, IDXGIOutput1,
    IDXGIOutputDuplication, IDXGIResource,
};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::core::Interface;

use super::Backdrop;
use crate::d3d::{create_srv, empty_texture};
use crate::gpu::Gpu;
use shell_domain::BackdropTier;
use shell_ui::ScreenRect;

struct Acquired<'a>(&'a IDXGIOutputDuplication);

impl Drop for Acquired<'_> {
    fn drop(&mut self) {
        // SAFETY: An Acquired only exists after AcquireNextFrame succeeded and
        // releases that exact frame once.
        unsafe {
            let _ = self.0.ReleaseFrame();
        }
    }
}

pub fn capture(gpu: &Gpu, monitor: HMONITOR, monitor_rect: ScreenRect) -> Result<Backdrop, String> {
    let adapter: IDXGIAdapter1 = gpu
        .adapter()
        .cast()
        .map_err(|error| format!("adapter cast: {error}"))?;
    let mut found = None;
    for index in 0..16u32 {
        // SAFETY: Enumerates the live adapter's outputs until DXGI reports no more.
        let Ok(output) = (unsafe { adapter.EnumOutputs(index) }) else {
            break;
        };
        // SAFETY: Describes the live output.
        let desc = unsafe { output.GetDesc() }.map_err(|error| format!("output desc: {error}"))?;
        let rect = desc.DesktopCoordinates;
        let same_rect = rect.left == monitor_rect.x
            && rect.top == monitor_rect.y
            && rect.right == monitor_rect.right()
            && rect.bottom == monitor_rect.bottom();
        if desc.Monitor == monitor || same_rect {
            found = Some((output, desc));
            break;
        }
    }
    let (output, desc) =
        found.ok_or_else(|| "no DXGI output matched the Dock's monitor".to_owned())?;
    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY {
        return Err(format!(
            "rotated output ({:?}) not supported by this fallback",
            desc.Rotation
        ));
    }
    let output1: IDXGIOutput1 = output
        .cast()
        .map_err(|error| format!("IDXGIOutput1 cast: {error}"))?;
    // SAFETY: The output belongs to the adapter of this live D3D11 device.
    let duplication = unsafe { output1.DuplicateOutput(gpu.device()) }
        .map_err(|error| format!("DuplicateOutput: {error}"))?;
    let mut last_error = "no frame acquired".to_owned();
    for _ in 0..4 {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        // SAFETY: Local out-pointers for one AcquireNextFrame call.
        match unsafe { duplication.AcquireNextFrame(500, &mut info, &mut resource) } {
            Ok(()) => {
                let _frame = Acquired(&duplication);
                let resource =
                    resource.ok_or_else(|| "AcquireNextFrame returned no resource".to_owned())?;
                let source: ID3D11Texture2D = resource
                    .cast()
                    .map_err(|error| format!("desktop resource cast: {error}"))?;
                let mut source_desc =
                    windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE2D_DESC::default();
                // SAFETY: Local out-pointer for the live duplication texture.
                unsafe { source.GetDesc(&mut source_desc) };
                if source_desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
                    return Err(format!(
                        "unexpected duplication format {:?}",
                        source_desc.Format
                    ));
                }
                let (width, height) = (source_desc.Width, source_desc.Height);
                let destination =
                    empty_texture(gpu.device(), width, height, DXGI_FORMAT_B8G8R8A8_UNORM, 0)
                        .map_err(|error| format!("desktop copy texture: {error}"))?;
                // SAFETY: Both textures are live on the same device and have
                // the dimensions/format checked just above.
                unsafe { gpu.context().CopyResource(&destination, &source) };
                drop(_frame);
                let srv = create_srv(gpu.device(), &destination)
                    .map_err(|error| format!("desktop SRV: {error}"))?;
                return Ok(Backdrop {
                    tier: BackdropTier::DxgiFallback,
                    _texture: destination,
                    srv,
                    size: (width, height),
                    detail: format!("DXGI desktop duplication {width}x{height}"),
                });
            }
            Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                last_error = format!("AcquireNextFrame timeout: {error}");
            }
            Err(error) => {
                return Err(format!("AcquireNextFrame: {error}"));
            }
        }
    }
    Err(last_error)
}
