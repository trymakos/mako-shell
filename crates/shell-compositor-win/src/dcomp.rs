//! DirectComposition premultiplied swap-chain surface.
//!
//! Extracted from legacy `platform-windows/src/dcomp.rs` at `bd5419d`
//! (`DCompContext`, `DCompWindowSurface::create_surface`, backbuffer, present,
//! resize and detach-on-drop). The frame-turn bookkeeping is omitted because
//! this slice has no continuous animation loop.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2, IDXGISwapChain1,
};
use windows::core::Interface;

use crate::gpu::Gpu;

pub struct DCompContext {
    gpu: Gpu,
    factory: IDXGIFactory2,
    dcomp: IDCompositionDevice,
}

impl DCompContext {
    pub fn new(gpu: Gpu) -> Option<Self> {
        let dxgi_device = gpu
            .device()
            .cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice>()
            .ok()?;
        // SAFETY: Both objects are on the same live D3D11 device; `GetParent`
        // and `DCompositionCreateDevice` return owned COM references.
        let factory: IDXGIFactory2 = unsafe { gpu.adapter().GetParent() }.ok()?;
        // SAFETY: Creates a DirectComposition device bound to our D3D11 device.
        let dcomp: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device) }.ok()?;
        Some(Self {
            gpu,
            factory,
            dcomp,
        })
    }

    /// Creates a premultiplied-alpha flip-model composition swap chain bound to
    /// `hwnd`. The window must be created with `WS_EX_NOREDIRECTIONBITMAP`.
    pub fn create_surface(
        &self,
        hwnd: HWND,
        width: u32,
        height: u32,
    ) -> Option<DCompWindowSurface> {
        let w = width.max(1);
        let h = height.max(1);
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: w,
            Height: h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        // SAFETY: The factory and device are live and on this thread. The
        // resulting swap chain, target and visual are owned by the returned struct.
        let swap_chain = unsafe {
            self.factory
                .CreateSwapChainForComposition(self.gpu.device(), &desc, None)
        }
        .ok()?;
        // SAFETY: `hwnd` is a live top-level window created by this host.
        let target = unsafe { self.dcomp.CreateTargetForHwnd(hwnd, true) }.ok()?;
        // SAFETY: Creates an empty visual tree owned by the returned surface.
        let visual = unsafe { self.dcomp.CreateVisual() }.ok()?;
        // SAFETY: The swap chain is alive through the call; Commit publishes the
        // target root atomically, as in the legacy implementation.
        unsafe {
            visual.SetContent(&swap_chain).ok()?;
            target.SetRoot(&visual).ok()?;
            self.dcomp.Commit().ok()?;
        }
        Some(DCompWindowSurface {
            _gpu: self.gpu.clone(),
            dcomp: self.dcomp.clone(),
            swap_chain,
            _target: target,
            _visual: visual,
            width: w,
            height: h,
        })
    }
}

/// A premultiplied B8G8R8A8 composition surface for one HWND.
pub struct DCompWindowSurface {
    _gpu: Gpu,
    dcomp: IDCompositionDevice,
    swap_chain: IDXGISwapChain1,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual,
    width: u32,
    height: u32,
}

impl DCompWindowSurface {
    pub fn backbuffer(&self) -> Result<ID3D11Texture2D, String> {
        // SAFETY: Called between presents, before the next resize.
        unsafe { self.swap_chain.GetBuffer(0) }.map_err(|error| error.to_string())
    }

    pub fn resize_if_needed(&mut self, width: u32, height: u32) -> bool {
        let w = width.max(1);
        let h = height.max(1);
        if self.width == w && self.height == h {
            return true;
        }
        // SAFETY: The caller has released the render target view for the old
        // backbuffer before calling this, as in the legacy implementation.
        let ok = unsafe {
            self.swap_chain.ResizeBuffers(
                0,
                w,
                h,
                DXGI_FORMAT_B8G8R8A8_UNORM,
                DXGI_SWAP_CHAIN_FLAG(0),
            )
        }
        .is_ok();
        if ok {
            self.width = w;
            self.height = h;
            // SAFETY: Commit the changed surface size to DWM.
            let _ = unsafe { self.dcomp.Commit() };
        }
        ok
    }

    /// Present the current backbuffer. `sync` is the DXGI sync interval.
    pub fn present(&self, sync: u32) -> Result<(), String> {
        // SAFETY: The UI thread owns the render and the flip on one device.
        unsafe { self.swap_chain.Present(sync, DXGI_PRESENT(0)) }
            .ok()
            .map_err(|error| error.to_string())
    }
}

impl Drop for DCompWindowSurface {
    fn drop(&mut self) {
        // SAFETY: Detach the swap chain and commit so DWM releases its server
        // references immediately; this mirrors legacy `DCompWindowSurface::drop`.
        unsafe {
            let _ = self._visual.SetContent(None);
            let _ = self._target.SetRoot(None);
            let _ = self.dcomp.Commit();
        }
    }
}
