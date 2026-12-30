use std::collections::HashMap;

use shell_domain::{
    DockModel, DockStrings, ShellLocale, WindowId, WindowInfo, build_item_menu, normalize_app_id,
};
use shell_ui::{
    DockAnimator, DockHit, IconBitmap, ScreenRect, build_dynamic_atlas, compute_menu_layout,
    downscale_area_premul, hit_test_scene, magnification_curve, render_menu_overlay,
};

const MONITOR: ScreenRect = ScreenRect::new(0, 0, 1920, 1080);
const WORK: ScreenRect = ScreenRect::new(0, 0, 1920, 1040);

fn sample_model() -> DockModel {
    let mut model = DockModel::default_pins(ShellLocale::EnUs);
    model.sync_windows(
        &[
            WindowInfo {
                id: WindowId(1),
                app_id: normalize_app_id(r"C:\Windows\explorer.exe"),
                title: "Home".into(),
                exec_path: r"C:\Windows\explorer.exe".into(),
                monitor_id: "DISPLAY1".into(),
                is_minimized: false,
                is_focused: false,
            },
            WindowInfo {
                id: WindowId(2),
                app_id: normalize_app_id(r"C:\Apps\Code.exe"),
                title: "lib.rs".into(),
                exec_path: r"C:\Apps\Code.exe".into(),
                monitor_id: "DISPLAY1".into(),
                is_minimized: false,
                is_focused: true,
            },
        ],
        None,
    );
    model
}

#[test]
fn magnification_curve_matches_macos_cosine_squared_and_settles_to_idle() {
    assert!((magnification_curve(100.0, 100.0, 1.75, 168.0) - 1.75).abs() < 1e-4);
    assert!((magnification_curve(268.0, 100.0, 1.75, 168.0) - 1.0).abs() < 1e-4);
    let mid = magnification_curve(184.0, 100.0, 1.75, 168.0);
    assert!(
        mid > 1.3 && mid < 1.45,
        "mid cosine-squared expected ~1.375, got {mid}"
    );

    let model = sample_model();
    let mut anim = DockAnimator::new(true);
    let rest = anim.compute_scene(model.items(), 96, MONITOR, WORK, true);
    let target_x = rest.icons[2].rect.x + rest.icons[2].rect.width * 0.5;
    anim.set_hover(Some(target_x));

    let mut steps = 0;
    while anim.step(model.items(), 1.0 / 120.0, 96, MONITOR, WORK, true) {
        steps += 1;
        assert!(steps < 240, "hover magnification must settle within 2 s");
    }
    let magnified = anim.compute_scene(model.items(), 96, MONITOR, WORK, true);
    assert!(magnified.icons[2].scale > 1.6);
    assert!(magnified.pill.width > rest.pill.width + 20.0);
    assert_eq!(
        magnified.rest_pill.y, rest.rest_pill.y,
        "resting pill top must stay stable for menu anchoring"
    );

    anim.set_hover(None);
    let mut settle_steps = 0;
    while anim.step(model.items(), 1.0 / 120.0, 96, MONITOR, WORK, true) {
        settle_steps += 1;
        assert!(settle_steps < 240, "hover clear must settle to 0% idle");
    }
    let settled = anim.compute_scene(model.items(), 96, MONITOR, WORK, true);
    assert!((settled.icons[2].scale - 1.0).abs() < 0.01);
}

#[test]
fn dock_scene_places_separator_running_dots_and_auto_hide_slide() {
    let model = sample_model();
    let mut anim = DockAnimator::new(true);
    let scene = anim.compute_scene(model.items(), 96, MONITOR, WORK, true);
    assert!(
        scene.separator.is_some(),
        "pinned + running needs separator"
    );
    assert!(
        scene.icons[0].dot.is_some(),
        "running Explorer gets indicator dot"
    );
    assert!(scene.icons[1].dot.is_none(), "idle Settings has no dot");
    assert!(
        scene.icons[4].dot.is_some(),
        "running Code gets indicator dot"
    );

    let hit_pt = (
        scene.icons[0].rect.x + scene.icons[0].rect.width * 0.5,
        scene.icons[0].rect.y + scene.icons[0].rect.height * 0.5,
    );
    assert_eq!(hit_test_scene(&scene, hit_pt.0, hit_pt.1), DockHit::Item(0));
    assert_eq!(hit_test_scene(&scene, 1.0, 1.0), DockHit::None);

    anim.set_hidden(true);
    while anim.step(model.items(), 1.0 / 120.0, 96, MONITOR, WORK, true) {}
    let hidden = anim.compute_scene(model.items(), 96, MONITOR, WORK, true);
    assert!(
        hidden.pill.y > scene.pill.y + 40.0,
        "hidden Dock pill slides below its resting position"
    );
}

#[test]
fn dynamic_atlas_uses_real_os_bitmap_and_downscales_cleanly() {
    let red_bgra = 0xFFFF_0000u32; // opaque red in premultiplied BGRA (A=255, R=255)
    let raw = IconBitmap {
        width: 128,
        height: 128,
        pixels: vec![red_bgra; 128 * 128],
    };
    let mip = downscale_area_premul(raw, 64);
    assert_eq!((mip.width, mip.height), (64, 64));
    assert_eq!(mip.pixels[0], red_bgra);

    let model = sample_model();
    let mut os_icons = HashMap::new();
    os_icons.insert("code".to_owned(), mip);
    let atlas = build_dynamic_atlas(model.items(), &os_icons, true, 1.0);
    let uv = atlas.item_uv(4);
    assert!(uv[2] > uv[0] && uv[3] > uv[1]);
    let dot_uv = atlas.dot_uv();
    assert!(dot_uv[2] > dot_uv[0]);
    let solid_uv = atlas.solid_uv();
    assert!(solid_uv[2] > solid_uv[0]);
}

#[test]
fn glass_menu_anchors_above_resting_pill_and_renders_pixels() {
    let model = sample_model();
    let strings = DockStrings::for_locale(ShellLocale::EnUs);
    let entries = build_item_menu(&model.items()[4], strings);
    let layout = compute_menu_layout(&entries, 960, 970, MONITOR, 1.0);
    assert!(layout.window.y + layout.pill.bottom() as i32 <= 970);
    assert!(layout.rows.len() == entries.len());
    let first = &layout.rows[0];
    let hit = layout.hit_row(
        first.rect.x + first.rect.width * 0.5,
        first.rect.y + first.rect.height * 0.5,
    );
    assert_eq!(hit, Some(0));

    let overlay = render_menu_overlay(&layout, Some(0), true, None);
    assert_eq!(overlay.width, layout.canvas.width);
    assert_eq!(overlay.height, layout.canvas.height);
    assert!(
        overlay.pixels.iter().any(|&px| (px >> 24) > 0),
        "rendered menu overlay must contain visible pixels"
    );
}
