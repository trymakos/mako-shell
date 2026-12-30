#![forbid(unsafe_code)]

//! Pure Dock layout, magnification physics, icon atlas, and Liquid Glass menu UI.
//!
//! No Win32, DirectComposition or GPU code lives here.

mod dynamic_atlas;
mod icons;
mod layout;
mod magnify;
mod menu_layout;
mod menu_paint;
mod paint;

pub use dynamic_atlas::{DynamicAtlas, IconBitmap, build_dynamic_atlas, downscale_area_premul};
pub use icons::{IconAtlas, build_icon_atlas};
pub use layout::{
    CANVAS_MARGIN_DIP, DockLayout, ICON_CELL_DIP, IconSlot, PixelSize, RectF, ScreenRect, compute,
    hit_test, sdk_dock_style,
};
pub use magnify::{
    DockAnimator, DockHit, DockIconSlot, DockScene, Spring1D, hit_test_scene, magnification_curve,
};
pub use menu_layout::{
    GlassMenuLayout, MENU_ITEM_HEIGHT_DIPS, MENU_SEPARATOR_HEIGHT_DIPS, MENU_SHADOW_PAD_DIPS,
    MENU_TEXT_DIPS, MenuRowLayout, compute_menu_layout, concentric_menu_radii,
};
pub use menu_paint::render_menu_overlay;
