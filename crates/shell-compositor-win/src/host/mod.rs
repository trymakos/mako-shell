//! Multi-monitor Dock host entry point, launch options, and UI thread startup.

mod actions;
mod app;
mod context;
mod shared;
mod surface;
mod timer;

pub use shared::DockHandle;

use std::collections::HashMap;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use shell_domain::{
    BackdropPreference, DockDisplays, DockHideMode, DockModel, ThemePreference, resolve_dark,
    target_displays,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::DwmIsCompositionEnabled;
use windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity;

use crate::dcomp::DCompContext;
use crate::glass::GlassRenderer;
use crate::glass_menu::GlassMenuHost;
use crate::gpu::Gpu;
use crate::logging::log;
use crate::monitors::{detect_system_locale, display_refresh_hz, enumerate_monitors};
use crate::overlay::OverlayRenderer;
use crate::tracker::{WinEventHooks, enumerate_windows};
use crate::win_icons::OsIconCache;

use self::app::MultiDockApp;
use self::surface::DockSurface;
use self::timer::FrameTimer;

/// Launch options for the multi-monitor Dock host.
#[derive(Debug, Clone)]
pub struct DockOptions {
    pub initial_theme: ThemePreference,
    pub tier: BackdropPreference,
    pub displays: DockDisplays,
    pub hide_mode: DockHideMode,
    pub magnification: bool,
    pub settings_exe: Option<PathBuf>,
}

impl Default for DockOptions {
    fn default() -> Self {
        Self {
            initial_theme: ThemePreference::System,
            tier: BackdropPreference::Auto,
            displays: DockDisplays::All,
            hide_mode: DockHideMode::Never,
            magnification: true,
            settings_exe: None,
        }
    }
}

/// Owns the UI thread and exposes the thread-safe control handle.
pub struct DockHost {
    handle: DockHandle,
    thread: Option<JoinHandle<()>>,
}

impl DockHost {
    pub fn spawn(options: DockOptions) -> Result<Self, String> {
        let handle = DockHandle::new();
        let ui_handle = handle.clone();
        let thread = std::thread::Builder::new()
            .name("mako-shell-ui".to_owned())
            .spawn(move || {
                if let Err(error) = run_ui(&ui_handle, &options) {
                    log(&format!("fatal: {error}"));
                    ui_handle.fail(error);
                }
                ui_handle.mark_exited();
            })
            .map_err(|error| format!("spawn UI thread: {error}"))?;
        Ok(Self {
            handle,
            thread: Some(thread),
        })
    }

    pub fn handle(&self) -> DockHandle {
        self.handle.clone()
    }

    pub fn join(mut self) -> Result<(), String> {
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| "Dock UI thread panicked".to_owned())?;
        }
        Ok(())
    }
}

fn run_ui(handle: &DockHandle, options: &DockOptions) -> Result<(), String> {
    // SAFETY: Initializes COM on the UI thread for WinRT WGC capture.
    let _ = unsafe {
        windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        )
    };
    // SAFETY: Queries current DWM composition state.
    let composition = unsafe { DwmIsCompositionEnabled() }
        .map(|enabled| enabled.as_bool())
        .unwrap_or(false);
    let gpu = Gpu::new().ok_or_else(|| "D3D11 device creation failed".to_owned())?;
    log(&format!(
        "gpu: adapter={} dwm_composition={composition}",
        gpu.adapter_name()
    ));
    let dcomp = DCompContext::new(gpu.clone())
        .ok_or_else(|| "DirectComposition device creation failed".to_owned())?;
    let glass = GlassRenderer::new(&gpu)?;
    let overlay = OverlayRenderer::new(&gpu)?;
    let locale = detect_system_locale();
    let dark = resolve_dark(options.initial_theme, context::system_prefers_dark()).dark;
    let all_monitors = enumerate_monitors();
    if all_monitors.is_empty() {
        return Err("no active display monitors found".to_owned());
    }
    let specs: Vec<_> = all_monitors.iter().map(|(_, s)| s.clone()).collect();
    let wanted = target_displays(options.displays, &specs);
    let mut model = DockModel::default_pins(locale);
    model.sync_windows(&enumerate_windows(&all_monitors), None);

    let mut surfaces = Vec::with_capacity(wanted.len());
    let mut primary_hwnd: Option<HWND> = None;
    let empty_icons = HashMap::new();
    for (idx, spec) in wanted.iter().enumerate() {
        let (hmon, _) = all_monitors
            .iter()
            .find(|(_, m)| m.id == spec.id)
            .ok_or_else(|| "monitor handle missing".to_owned())?;
        let (surf, tried) = DockSurface::new(
            &gpu,
            &dcomp,
            &overlay,
            *hmon,
            spec.clone(),
            model.items(),
            &empty_icons,
            options.tier,
            dark,
            options.magnification,
            primary_hwnd,
            idx,
        )?;
        for line in tried {
            log(&format!("capture[{}]: attempted {line}", spec.id));
        }
        if primary_hwnd.is_none() {
            primary_hwnd = Some(surf.hwnd);
        }
        surfaces.push(surf);
    }
    let main_hwnd = primary_hwnd.expect("at least one monitor");
    let mut icons = OsIconCache::new(main_hwnd);
    for item in model.items() {
        icons.ensure_requested(
            &item.app_id,
            &item.exec_path,
            item.primary_window().map(|w| w.id),
        );
    }
    let menu = GlassMenuHost::new(&dcomp)?;
    let hooks = WinEventHooks::install(main_hwnd);
    let hz = display_refresh_hz();
    let mut app = MultiDockApp {
        handle: handle.clone(),
        options: options.clone(),
        gpu,
        dcomp,
        glass,
        overlay,
        icons,
        menu,
        menu_surface: None,
        _hooks: hooks,
        timer: FrameTimer::new(),
        frame_interval: Duration::from_micros(1_000_000 / u64::from(hz)),
        started: Instant::now(),
        last_step: None,
        locale,
        theme: options.initial_theme,
        dark,
        hide_mode: options.hide_mode,
        displays_mode: options.displays,
        magnification: options.magnification,
        all_monitors,
        model,
        surfaces,
        present_count: 0,
        capture_count: wanted.len() as u64,
        theme_generation: 0,
        settings_generation: 0,
        config_generation: 0,
        quit: false,
    };

    app.render_all("initial")?;
    handle.set_hwnd(main_hwnd.0 as isize);
    for s in &app.surfaces {
        context::show_window(s.hwnd);
    }
    let mut affinity = u32::MAX;
    // SAFETY: Queries display affinity of primary Dock window.
    let _ = unsafe { GetWindowDisplayAffinity(main_hwnd, &mut affinity) };
    let wda = if affinity == 0 {
        "WDA_NONE".to_owned()
    } else {
        format!("unexpected 0x{affinity:08x}")
    };
    let first = &app.surfaces[0];
    let status_tier = first.backdrop.tier.label().to_owned();
    let capture_detail = first.backdrop.detail.clone();
    let adapter = app.gpu.adapter_name().to_owned();
    let dock_count = app.surfaces.len();
    let tracked_apps = app.model.items().len();
    let captures = app.capture_count;
    handle.update(|s| {
        s.tier = status_tier;
        s.requested_tier = match options.tier {
            BackdropPreference::Auto => "auto".into(),
            BackdropPreference::Force(t) => format!("forced:{}", t.label()),
        };
        s.capture_detail = capture_detail;
        s.theme = options.initial_theme;
        s.dark = dark;
        s.adapter = adapter;
        s.dock_count = dock_count;
        s.tracked_apps = tracked_apps;
        s.hide_mode = options.hide_mode;
        s.magnification = options.magnification;
        s.displays = options.displays;
        s.capture_count = captures;
        s.wda = wda;
        s.ready = true;
        s.idle = true;
    });
    log(&format!(
        "ui: ready docks={dock_count} apps={tracked_apps} refresh={hz}Hz (0% idle when settled)"
    ));

    let mut wait = app.step_and_process()?;
    while !app.quit {
        if !app.timer.wait_and_pump(wait) {
            break;
        }
        wait = app.step_and_process()?;
    }

    handle.clear_hwnd();
    for surf in app.surfaces.drain(..) {
        surf.destroy();
    }
    Ok(())
}
