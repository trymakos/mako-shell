//! Isolated Windows compositor & OS integration crate for `mako-shell`.
//!
//! All Win32, Direct3D 11, DirectComposition, HLSL, capture, window-tracking,
//! and icon-extraction FFI lives here behind explicit `// SAFETY:` comments.

mod auto_hide;
mod blur;
mod capture;
mod d3d;
mod dcomp;
mod glass;
mod glass_menu;
mod gpu;
mod host;
mod launch;
mod logging;
mod monitors;
mod overlay;
mod tracker;
mod win_icons;

pub use host::{DockHandle, DockHost, DockOptions};
pub use logging::log;
