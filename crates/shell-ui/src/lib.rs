#![forbid(unsafe_code)]

//! Pure layout and CPU icon art for the first Dock surface.
//!
//! Geometry comes from the B5 `mako-theme` Dock tokens. Nothing here touches
//! Win32, DirectComposition, capture or a GPU.

mod icons;
mod layout;
mod paint;

pub use icons::{IconAtlas, build_icon_atlas};
pub use layout::{
    CANVAS_MARGIN_DIP, DockLayout, ICON_CELL_DIP, IconSlot, PixelSize, RectF, ScreenRect, compute,
    hit_test, sdk_dock_style,
};
pub use paint::rgb;
