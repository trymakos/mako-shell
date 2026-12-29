//! The Windows host and compositor for the first shell vertical slice.
//!
//! All Win32, DirectComposition, D3D11, capture and HLSL FFI is isolated here.
//! The pure crates (`shell-domain`, `shell-ui`, `shell-ipc`) have no OS calls.
//!
//! Provenance: `gpu.rs` and `dcomp.rs` are focused extractions of the legacy
//! `shell/platform-windows/src/{gpu,dcomp}.rs` at `bd5419d`; the Dock glass
//! HLSL and the blur pass are copied from the same legacy tree. The capture
//! modules are a compact new host loop around the same Windows APIs because
//! the legacy capture worker is >7,000 lines and pulls the whole Dock/menu
//! cluster. See `docs/extraction-map.md` for the exact split.

mod blur;
mod capture;
mod d3d;
mod dcomp;
mod glass;
mod gpu;
mod host;
mod launch;
mod logging;
mod overlay;

pub use host::{DockHandle, DockHost, DockOptions};
pub use logging::log;
