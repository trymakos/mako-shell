//! Dock host: startup, render orchestration, message loop and command handling.

mod context;
mod recapture;
mod shared;

pub use shared::DockHandle;

use std::path::PathBuf;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::DwmIsCompositionEnabled;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowDisplayAffinity, PostMessageW, WM_CLOSE};

use shell_domain::{BackdropPreference, DockAction, ThemePreference, resolve_dark};
use shell_ipc::StatusSize;
use shell_ui::{DockLayout, IconAtlas, build_icon_atlas, compute};

use crate::blur::{Backdrop as BlurSource, GlassBlur};
use crate::capture::{self, Backdrop};
use crate::dcomp::DCompContext;
use crate::glass::{BLUR_DIPS, GlassBackdrop, GlassRenderer};
use crate::gpu::Gpu;
use crate::launch;
use crate::logging::log;
use crate::overlay::OverlayRenderer;

use self::context::WindowContext;
use self::recapture::recapture;
use self::shared::DockCommand;

/// Options for one Dock launch.
#[derive(Debug, Clone)]
pub struct DockOptions {
    pub initial_theme: ThemePreference,
    pub tier: BackdropPreference,
    pub settings_exe: Option<PathBuf>,
}

impl Default for DockOptions {
    fn default() -> Self {
        Self {
            initial_theme: ThemePreference::System,
            tier: BackdropPreference::Auto,
            settings_exe: None,
        }
    }
}

/// Owns the UI thread and exposes the control handle.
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

struct App {
    handle: DockHandle,
    options: DockOptions,
    gpu: Gpu,
    monitor: HMONITOR,
    _dcomp: DCompContext,
    surface: crate::dcomp::DCompWindowSurface,
    glass: GlassRenderer,
    overlay: OverlayRenderer,
    backdrop: Backdrop,
    blurred: windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView,
    _blur: GlassBlur,
    atlas: IconAtlas,
    actions: Vec<DockAction>,
    layout: DockLayout,
    theme: ThemePreference,
    dark: bool,
    hwnd: HWND,
    window_context: Box<WindowContext>,
    hovered: Option<DockAction>,
    present_count: u64,
    capture_count: u64,
    theme_generation: u64,
    settings_generation: u64,
}

fn status_sizes(layout: &DockLayout) -> (StatusSize, StatusSize) {
    let canvas = StatusSize {
        width: layout.canvas.width,
        height: layout.canvas.height,
    };
    let surface = StatusSize {
        width: layout.pill.width.round() as u32,
        height: layout.pill.height.round() as u32,
    };
    (canvas, surface)
}

fn render_frame(app: &mut App, reason: &str) -> Result<(), String> {
    let blurred_scale = [
        1.0 / app.layout.monitor.width.max(1) as f32,
        1.0 / app.layout.monitor.height.max(1) as f32,
    ];
    let backdrop = GlassBackdrop {
        desktop: &app.backdrop.srv,
        blurred: &app.blurred,
        blurred_scale,
    };
    app.glass
        .draw(&mut app.surface, &app.layout, app.dark, &backdrop)?;
    app.overlay.draw(
        &app.surface,
        &app.layout,
        &app.atlas,
        app.window_context.hovered,
    )?;
    app.surface
        .present(1)
        .map_err(|error| format!("swap-chain Present: {error}"))?;
    app.present_count += 1;
    let present = app.present_count;
    let (canvas, surface) = status_sizes(&app.layout);
    let dpi = app.layout.dpi;
    app.handle.update(move |status| {
        status.present_count = present;
        status.canvas = canvas;
        status.surface = surface;
        status.dpi = dpi;
        status.idle = true;
    });
    log(&format!(
        "render: present={present} reason={reason} canvas={}x{} pill={}x{}",
        canvas.width, canvas.height, surface.width, surface.height
    ));
    Ok(())
}

fn launch_action(app: &mut App, action: DockAction) {
    let result = launch::perform(action, app.options.settings_exe.as_deref());
    if action == DockAction::Settings {
        app.settings_generation += 1;
    }
    let generation = app.settings_generation;
    match result {
        Ok(detail) => {
            log(&format!("action: {} -> {detail}", action.id()));
            app.handle.update(move |status| {
                status.last_error = None;
                if action == DockAction::Settings {
                    status.settings_generation = generation;
                    status.settings_launch = detail;
                }
            });
        }
        Err(error) => {
            log(&format!("action: {} failed: {error}", action.id()));
            let detail = format!("{} failed: {error}", action.id());
            let settings_detail = format!("failed: {error}");
            app.handle.update(move |status| {
                status.last_error = Some(detail.clone());
                if action == DockAction::Settings {
                    status.settings_generation = generation;
                    status.settings_launch = settings_detail;
                }
            });
        }
    }
}

fn apply_theme(app: &mut App, mode: ThemePreference) -> Result<(), String> {
    let system_dark = context::system_prefers_dark();
    let resolved = resolve_dark(mode, system_dark);
    app.theme = mode;
    let next_generation = app.theme_generation + 1;
    let appearance_changed = resolved.dark != app.dark;
    app.dark = resolved.dark;
    app.hovered = None;
    app.layout = compute(
        &app.actions,
        app.layout.dpi,
        app.layout.monitor,
        app.layout.work,
        app.dark,
    );
    context::set_position(app.hwnd, &app.layout)?;
    app.window_context.set_layout(app.layout.clone());
    if appearance_changed {
        app.atlas = build_icon_atlas(&app.actions, app.dark, app.layout.scale);
        app.overlay.set_atlas(&app.atlas)?;
    }
    let dark = app.dark;
    let (canvas, surface) = status_sizes(&app.layout);
    let dpi = app.layout.dpi;
    app.handle.update(move |status| {
        status.theme = mode;
        status.dark = dark;
        status.canvas = canvas;
        status.surface = surface;
        status.dpi = dpi;
    });
    log(&format!(
        "ipc: theme.set mode={} dark={dark} generation={next_generation} rendering",
        mode.label()
    ));
    render_frame(app, "theme")?;
    app.theme_generation = next_generation;
    app.handle.update(move |status| {
        status.theme_generation = next_generation;
    });
    log(&format!(
        "ipc: theme.set mode={} applied live; frame presented",
        mode.label()
    ));
    Ok(())
}

fn process_pending(app: &mut App) -> Result<(), String> {
    if let Some(action) = app.window_context.pending_action.take() {
        launch_action(app, action);
    }
    if app.window_context.pending_refresh {
        app.window_context.pending_refresh = false;
        log("event: foreground changed; recapturing backdrop");
        if let Err(error) = recapture(app) {
            log(&format!("event: foreground recapture failed: {error}"));
            let detail = format!("foreground recapture failed: {error}");
            app.handle.update(move |status| {
                status.last_error = Some(detail);
            });
        }
    }
    if app.window_context.hovered != app.hovered {
        app.hovered = app.window_context.hovered;
        render_frame(app, "hover")?;
    }
    let commands = app.handle.take_commands();
    for command in commands {
        match command {
            DockCommand::SetTheme(mode) => apply_theme(app, mode)?,
            DockCommand::Refresh => recapture(app)?,
            DockCommand::OpenSettings => launch_action(app, DockAction::Settings),
            DockCommand::Quit => {
                log("ipc: quit requested");
                // SAFETY: Posts to the live Dock window; closing goes through
                // WM_CLOSE -> WM_DESTROY -> PostQuitMessage and stops capture.
                let posted =
                    unsafe { PostMessageW(Some(app.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                if posted.is_err() {
                    app.window_context.quit = true;
                }
            }
        }
    }
    Ok(())
}

fn message_loop(app: &mut App) -> Result<(), String> {
    loop {
        if app.window_context.quit {
            break;
        }
        if !context::pump_once() {
            break;
        }
        process_pending(app)?;
    }
    Ok(())
}

fn run_ui(handle: &DockHandle, options: &DockOptions) -> Result<(), String> {
    // SAFETY: Initializes COM for this UI thread; the RPC_E_CHANGED_MODE case
    // is harmless for WinRT activation.
    let _ = unsafe {
        windows::Win32::System::Com::CoInitializeEx(
            None,
            windows::Win32::System::Com::COINIT_MULTITHREADED,
        )
    };
    // SAFETY: Queries the current DWM composition state.
    let composition = unsafe { DwmIsCompositionEnabled() }
        .map(|enabled| enabled.as_bool())
        .unwrap_or(false);
    log("ui: starting Dock host");
    let gpu = Gpu::new().ok_or_else(|| "D3D11 device creation failed".to_owned())?;
    log(&format!(
        "gpu: adapter={} dwm_composition={composition}",
        gpu.adapter_name()
    ));
    let dcomp = DCompContext::new(gpu.clone())
        .ok_or_else(|| "DirectComposition device creation failed".to_owned())?;
    let hwnd = context::create_window()?;
    let monitor = context::monitor_info(hwnd)?;
    let dpi = context::dpi_for(hwnd);
    let system_dark = context::system_prefers_dark();
    let resolved = resolve_dark(options.initial_theme, system_dark);
    let actions = vec![
        DockAction::Files,
        DockAction::Settings,
        DockAction::Terminal,
        DockAction::Notes,
    ];
    let layout = compute(&actions, dpi, monitor.monitor, monitor.work, resolved.dark);
    context::set_position(hwnd, &layout)?;
    let surface = dcomp
        .create_surface(hwnd, layout.canvas.width, layout.canvas.height)
        .ok_or_else(|| "DirectComposition surface creation failed".to_owned())?;
    let outcome = capture::capture_backdrop(&gpu, monitor.handle, monitor.monitor, options.tier)?;
    for line in &outcome.tried {
        log(&format!("capture: attempted {line}"));
    }
    let mut blur = GlassBlur::new(gpu.device(), outcome.backdrop.size)
        .map_err(|error| format!("glass blur setup: {error}"))?;
    let blurred = blur.of(
        gpu.context(),
        &BlurSource {
            view: &outcome.backdrop.srv,
            size: outcome.backdrop.size,
            used: outcome.backdrop.size,
            turn: 1,
        },
        BLUR_DIPS * layout.scale,
    );
    let glass = GlassRenderer::new(&gpu)?;
    let mut overlay = OverlayRenderer::new(&gpu)?;
    let atlas = build_icon_atlas(&actions, resolved.dark, layout.scale);
    overlay.set_atlas(&atlas)?;
    let window_context = Box::new(WindowContext::new(layout.clone()));
    let mut app = App {
        handle: handle.clone(),
        options: options.clone(),
        gpu,
        monitor: monitor.handle,
        _dcomp: dcomp,
        surface,
        glass,
        overlay,
        backdrop: outcome.backdrop,
        blurred,
        _blur: blur,
        atlas,
        actions,
        layout: layout.clone(),
        theme: options.initial_theme,
        dark: resolved.dark,
        hwnd,
        window_context,
        hovered: None,
        present_count: 0,
        capture_count: 1,
        theme_generation: 0,
        settings_generation: 0,
    };
    render_frame(&mut app, "initial")?;
    context::install_context(hwnd, app.window_context.as_mut() as *mut WindowContext);
    handle.set_hwnd(hwnd.0 as isize);
    let requested_tier = match options.tier {
        BackdropPreference::Auto => "auto".to_owned(),
        BackdropPreference::Force(tier) => format!("forced:{}", tier.label()),
    };
    let requested_for_log = requested_tier.clone();
    let (canvas, surface_size) = status_sizes(&app.layout);
    let tier = app.backdrop.tier.label().to_owned();
    let capture_detail = app.backdrop.detail.clone();
    let theme = app.theme;
    let dark = app.dark;
    let adapter = app.gpu.adapter_name().to_owned();
    let dpi = app.layout.dpi;
    let capture_count = app.capture_count;
    handle.update(move |status| {
        status.tier = tier;
        status.requested_tier = requested_tier;
        status.capture_detail = capture_detail;
        status.theme = theme;
        status.dark = dark;
        status.adapter = adapter;
        status.canvas = canvas;
        status.surface = surface_size;
        status.dpi = dpi;
        status.capture_count = capture_count;
        status.wda = "pending".to_owned();
    });
    context::show_window(hwnd);
    let mut affinity = u32::MAX;
    // SAFETY: Queries the display affinity of the live Dock window.
    let _ = unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity) };
    let wda = if affinity == 0 {
        "WDA_NONE".to_owned()
    } else {
        format!("unexpected 0x{affinity:08x}")
    };
    log(&format!(
        "surface: tier={} requested={requested_for_log} canvas={}x{} pill={}x{} dpi={dpi} adapter={adapter} wda={wda}",
        app.backdrop.tier.label(),
        app.layout.canvas.width,
        app.layout.canvas.height,
        app.layout.pill.width,
        app.layout.pill.height,
        adapter = app.gpu.adapter_name(),
    ));
    let wda_for_status = wda.clone();
    handle.update(move |status| {
        status.wda = wda_for_status;
        status.ready = true;
        status.idle = true;
    });
    log("ui: ready; message loop is event-driven (no timer, no frame loop)");
    let foreground_hook = context::install_foreground_hook();
    log(&format!(
        "event hook: foreground={}",
        foreground_hook.is_some()
    ));
    let mut result = process_pending(&mut app);
    if result.is_ok() {
        result = message_loop(&mut app);
    }
    if let Some(hook) = foreground_hook {
        context::uninstall_foreground_hook(hook);
    }
    handle.clear_hwnd();
    context::clear_context(hwnd);
    // SAFETY: Destroys the live top-level window if the loop did not already.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd) };
    app.window_context.quit = true;
    result
}
