use std::time::Duration;

use shell_domain::{
    DisplayRect, DockAction, DockAppsScope, DockDisplays, DockHideMode, DockMenuAction, DockModel,
    DockSlide, DockStrings, DockVisibility, MonitorSpec, ShellLocale, VisibilityInput, WindowId,
    WindowInfo, build_dock_menu, build_item_menu, filters_by_display, is_fullscreen_rect,
    normalize_app_id, reconcile_docks, target_displays,
};

fn win(id: u64, app: &str, title: &str, monitor: &str, focused: bool) -> WindowInfo {
    WindowInfo {
        id: WindowId(id),
        app_id: normalize_app_id(app),
        title: title.into(),
        exec_path: app.into(),
        monitor_id: monitor.into(),
        is_minimized: false,
        is_focused: focused,
    }
}

#[test]
fn dock_model_merges_pinned_and_running_apps_with_separator_and_display_filter() {
    let mut model = DockModel::default_pins(ShellLocale::EnUs);
    assert_eq!(model.items().len(), 4);
    assert!(!model.has_separator());

    let windows = vec![
        win(
            1,
            r"C:\Windows\explorer.exe",
            "Downloads",
            "DISPLAY1",
            false,
        ),
        win(
            2,
            r"C:\Program Files\Code\Code.exe",
            "main.rs - Code",
            "DISPLAY2",
            true,
        ),
    ];
    model.sync_windows(&windows, None);
    assert_eq!(model.items().len(), 5);
    assert!(model.has_separator());
    assert!(model.items()[0].is_running());
    assert_eq!(model.items()[4].app_id, "code");
    assert!(model.items()[4].is_focused);

    // Pinning moves the running app into the pinned section and removes the separator.
    assert!(model.toggle_pin("code"));
    assert!(!model.has_separator());
    assert!(model.items().iter().all(|item| item.pinned));

    // Unpinning returns a running app to the unpinned section.
    assert!(model.toggle_pin("code"));
    assert!(model.has_separator());

    // Filtering by DISPLAY1 hides unpinned apps only open on DISPLAY2 while keeping pins.
    model.sync_windows(&windows, Some("DISPLAY1"));
    assert_eq!(model.items().len(), 4);
    assert!(!model.has_separator());
}

#[test]
fn auto_hide_respects_delays_fullscreen_and_engaged_menu_hold() {
    let mut vis = DockVisibility::new();
    let t0 = Duration::from_secs(1);

    let out = vis.update(
        VisibilityInput {
            mode: DockHideMode::Always,
            ..VisibilityInput::default()
        },
        t0,
    );
    assert!(out.shown, "waits HIDE_DELAY before sliding away");
    assert!(out.edge_trigger);
    let hide_at = out.wake_at.expect("hide deadline");

    let out = vis.update(
        VisibilityInput {
            mode: DockHideMode::Always,
            ..VisibilityInput::default()
        },
        hide_at,
    );
    assert!(!out.shown, "hides once HIDE_DELAY elapses");

    // Touching the edge reveals after reveal_delay.
    let reveal = Duration::from_millis(120);
    let out = vis.update(
        VisibilityInput {
            mode: DockHideMode::Always,
            at_edge: true,
            reveal_delay: reveal,
            ..VisibilityInput::default()
        },
        hide_at + Duration::from_millis(10),
    );
    assert!(!out.shown);
    let wake = out.wake_at.expect("reveal deadline");
    let out = vis.update(
        VisibilityInput {
            mode: DockHideMode::Always,
            near_edge: true,
            reveal_delay: reveal,
            ..VisibilityInput::default()
        },
        wake,
    );
    assert!(out.shown, "reveals once reveal_delay elapses");

    // Engaged menu keeps the Dock open even during fullscreen; releasing hides immediately.
    let out = vis.update(
        VisibilityInput {
            mode: DockHideMode::Always,
            full_screen: true,
            engaged: true,
            ..VisibilityInput::default()
        },
        wake + Duration::from_secs(1),
    );
    assert!(out.shown);

    let out = vis.update(
        VisibilityInput {
            mode: DockHideMode::Always,
            full_screen: true,
            engaged: false,
            ..VisibilityInput::default()
        },
        wake + Duration::from_secs(2),
    );
    assert!(!out.shown);
    assert!(!out.edge_trigger, "no edge strip over fullscreen games");
}

#[test]
fn dock_slide_spring_converges_without_overshoot_to_settled() {
    let mut slide = DockSlide::shown();
    slide.set_hidden(true);
    let mut steps = 0;
    while slide.step(1.0 / 120.0) {
        assert!(slide.value() >= 0.0 && slide.value() <= 1.0);
        steps += 1;
        assert!(steps < 240, "slide must settle within 2 seconds");
    }
    assert!(slide.settled());
    assert_eq!(slide.value(), 1.0);
}

#[test]
fn multi_monitor_selection_reconciliation_and_fullscreen_detection() {
    let monitors = vec![
        MonitorSpec {
            id: "DISPLAY1".into(),
            is_primary: true,
            monitor: DisplayRect::new(0, 0, 1920, 1080),
            work: DisplayRect::new(0, 0, 1920, 1040),
            dpi: 96,
        },
        MonitorSpec {
            id: "DISPLAY2".into(),
            is_primary: false,
            monitor: DisplayRect::new(1920, 0, 2560, 1440),
            work: DisplayRect::new(1920, 0, 2560, 1400),
            dpi: 120,
        },
    ];
    assert_eq!(target_displays(DockDisplays::Main, &monitors).len(), 1);
    assert_eq!(target_displays(DockDisplays::All, &monitors).len(), 2);
    assert!(filters_by_display(
        DockDisplays::All,
        DockAppsScope::ThisDisplay
    ));
    assert!(!filters_by_display(
        DockDisplays::Main,
        DockAppsScope::ThisDisplay
    ));

    let (start, stop) = reconcile_docks(
        &["DISPLAY1".into(), "DISPLAY3".into()],
        &["DISPLAY1".into(), "DISPLAY2".into()],
    );
    assert_eq!(start, vec!["DISPLAY2"]);
    assert_eq!(stop, vec!["DISPLAY3"]);

    assert!(is_fullscreen_rect(
        DisplayRect::new(0, 0, 1920, 1080),
        DisplayRect::new(0, 0, 1920, 1080)
    ));
    assert!(!is_fullscreen_rect(
        DisplayRect::new(0, 0, 1920, 1040),
        DisplayRect::new(0, 0, 1920, 1080)
    ));
}

#[test]
fn context_menu_uses_i18n_catalog_for_item_and_dock_menus() {
    let mut model = DockModel::default_pins(ShellLocale::PtBr);
    model.sync_windows(
        &[win(42, r"C:\Apps\Code.exe", "editor.rs", "DISPLAY1", true)],
        None,
    );
    let strings = DockStrings::for_locale(ShellLocale::PtBr);
    let code_item = model.items().iter().find(|i| i.app_id == "code").unwrap();
    let entries = build_item_menu(code_item, strings);
    assert!(
        entries
            .iter()
            .any(|e| e.action == Some(DockMenuAction::FocusWindow(WindowId(42))))
    );
    assert!(entries.iter().any(
        |e| e.action == Some(DockMenuAction::TogglePin("code".into()))
            && e.label == strings.keep_in_dock
    ));
    assert!(
        entries
            .iter()
            .any(|e| e.action == Some(DockMenuAction::QuitApp("code".into()))
                && e.destructive
                && e.label == strings.quit)
    );

    let settings_item = model
        .items()
        .iter()
        .find(|i| i.builtin == Some(DockAction::Settings))
        .unwrap();
    let s_entries = build_item_menu(settings_item, strings);
    assert!(s_entries.iter().any(|e| e.label == strings.open));

    let dock_entries = build_dock_menu(true, true, strings);
    assert!(
        dock_entries
            .iter()
            .any(|e| e.action == Some(DockMenuAction::ToggleAutoHide)
                && e.label == strings.turn_hiding_off)
    );
    assert!(
        dock_entries
            .iter()
            .any(|e| e.action == Some(DockMenuAction::ToggleMagnification)
                && e.label == strings.turn_magnification_off)
    );
}
