//! Multi-monitor Dock UI-thread controller: window sync, events, visibility, and animation loop.

use std::time::{Duration, Instant};

use shell_domain::{
    DockAction, DockDisplays, DockHideMode, DockModel, MonitorSpec, NEAR_EDGE_DIPS, ShellLocale,
    ThemePreference, VisibilityInput,
};
use shell_ipc::StatusSize;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use crate::auto_hide::cursor_screen_pos;
use crate::dcomp::DCompContext;
use crate::glass::GlassRenderer;
use crate::glass_menu::GlassMenuHost;
use crate::gpu::Gpu;
use crate::logging::log;
use crate::overlay::OverlayRenderer;
use crate::tracker::{
    WinEventHooks, clear_windows_notify_flag, enumerate_windows, is_dock_covered,
    is_foreground_fullscreen_on,
};
use crate::win_icons::OsIconCache;

use super::DockOptions;
use super::shared::{DockCommand, DockHandle};
use super::surface::{self, DockSurface};
use super::timer::FrameTimer;

pub(crate) struct MultiDockApp {
    pub handle: DockHandle,
    pub options: DockOptions,
    pub gpu: Gpu,
    pub dcomp: DCompContext,
    pub glass: GlassRenderer,
    pub overlay: OverlayRenderer,
    pub icons: OsIconCache,
    pub menu: GlassMenuHost,
    pub menu_surface: Option<usize>,
    pub _hooks: WinEventHooks,
    pub timer: FrameTimer,
    pub frame_interval: Duration,
    pub started: Instant,
    pub last_step: Option<Instant>,
    pub locale: ShellLocale,
    pub theme: ThemePreference,
    pub dark: bool,
    pub hide_mode: DockHideMode,
    pub displays_mode: DockDisplays,
    pub magnification: bool,
    pub all_monitors: Vec<(HMONITOR, MonitorSpec)>,
    pub model: DockModel,
    pub surfaces: Vec<DockSurface>,
    pub present_count: u64,
    pub capture_count: u64,
    pub theme_generation: u64,
    pub settings_generation: u64,
    pub config_generation: u64,
    pub quit: bool,
}

impl MultiDockApp {
    pub(crate) fn primary_hwnd(&self) -> Option<HWND> {
        self.surfaces.first().map(|s| s.hwnd)
    }

    pub(crate) fn sync_windows(&mut self) -> Result<(), String> {
        clear_windows_notify_flag();
        let windows = enumerate_windows(&self.all_monitors);
        let prev_ids: Vec<(String, bool, bool)> = self
            .model
            .items()
            .iter()
            .map(|i| (i.app_id.clone(), i.is_running(), i.is_focused))
            .collect();
        self.model.sync_windows(&windows, None);
        for item in self.model.items() {
            let win = item.primary_window().map(|w| w.id);
            self.icons
                .ensure_requested(&item.app_id, &item.exec_path, win);
        }
        let next_ids: Vec<(String, bool, bool)> = self
            .model
            .items()
            .iter()
            .map(|i| (i.app_id.clone(), i.is_running(), i.is_focused))
            .collect();
        if prev_ids != next_ids {
            self.rebuild_all_atlases_and_render("windows")?;
        }
        let tracked = self.model.items().len();
        self.handle.update(|s| s.tracked_apps = tracked);
        Ok(())
    }

    pub(crate) fn rebuild_all_atlases_and_render(&mut self, reason: &str) -> Result<(), String> {
        let items = self.model.items().to_vec();
        let dark = self.dark;
        for surface in &mut self.surfaces {
            surface.recompute_scene(&items, dark)?;
            surface.rebuild_atlas(&self.overlay, &items, self.icons.map(), dark)?;
        }
        self.render_all(reason)
    }

    pub(crate) fn render_surface(&mut self, idx: usize, reason: &str) -> Result<(), String> {
        self.surfaces[idx].render(&self.glass, &self.overlay, self.dark)?;
        self.present_count += 1;
        let present = self.present_count;
        if idx == 0 {
            let scene = &self.surfaces[0].scene;
            let canvas = StatusSize {
                width: scene.canvas.width,
                height: scene.canvas.height,
            };
            let surface_sz = StatusSize {
                width: scene.pill.width.round() as u32,
                height: scene.pill.height.round() as u32,
            };
            let dpi = scene.dpi;
            self.handle.update(|s| {
                s.present_count = present;
                s.canvas = canvas;
                s.surface = surface_sz;
                s.dpi = dpi;
            });
        } else {
            self.handle.update(|s| s.present_count = present);
        }
        if reason != "anim" {
            log(&format!("render[{idx}]: present={present} reason={reason}"));
        }
        Ok(())
    }

    pub(crate) fn render_all(&mut self, reason: &str) -> Result<(), String> {
        for idx in 0..self.surfaces.len() {
            self.render_surface(idx, reason)?;
        }
        Ok(())
    }

    fn update_visibility(&mut self) -> Option<Duration> {
        let now = self.started.elapsed();
        let cursor = cursor_screen_pos();
        let mut ignore: Vec<HWND> = self.surfaces.iter().map(|s| s.hwnd).collect();
        ignore.push(self.menu.hwnd());
        for s in &self.surfaces {
            ignore.push(s.edge_trigger.hwnd());
        }
        let mut earliest_wake: Option<Duration> = None;
        for idx in 0..self.surfaces.len() {
            let mon = self.surfaces[idx].spec.monitor;
            let scale = self.surfaces[idx].scene.scale;
            let near_band = (NEAR_EDGE_DIPS * scale).round() as i32;
            let (at_edge, near_edge) = match cursor {
                Some((cx, cy)) if cx >= mon.x && cx < mon.right() => {
                    (cy >= mon.bottom() - 3, cy >= mon.bottom() - near_band)
                }
                _ => (false, false),
            };
            let over_dock = self.surfaces[idx].ctx.pointer.is_some();
            let engaged = self.menu.is_open() && self.menu_surface == Some(idx);
            let full_screen = is_foreground_fullscreen_on(mon);
            let covered = if self.hide_mode == DockHideMode::WhenCovered {
                is_dock_covered(self.surfaces[idx].rest_pill_screen(), &ignore)
            } else {
                false
            };
            let state = self.surfaces[idx].visibility.update(
                VisibilityInput {
                    mode: self.hide_mode,
                    full_screen,
                    covered,
                    over_dock,
                    at_edge,
                    reveal_delay: Duration::from_millis(80),
                    near_edge,
                    receiving: false,
                    engaged,
                },
                now,
            );
            self.surfaces[idx]
                .edge_trigger
                .sync(mon, state.edge_trigger);
            self.surfaces[idx].animator.set_hidden(!state.shown);
            if let Some(wake) = state.wake_at {
                let rem = wake.saturating_sub(now);
                earliest_wake = Some(earliest_wake.map_or(rem, |prev| prev.min(rem)));
            }
        }
        earliest_wake
    }

    pub(crate) fn step_and_process(&mut self) -> Result<Option<Duration>, String> {
        let (mut need_win, mut need_fg, mut need_icons, mut need_disp) =
            (false, false, false, false);
        let mut clicks = Vec::new();
        let mut right_clicks = Vec::new();
        for (idx, surf) in self.surfaces.iter_mut().enumerate() {
            if surf.ctx.quit {
                self.quit = true;
            }
            need_win |= std::mem::take(&mut surf.ctx.pending_windows);
            need_fg |= std::mem::take(&mut surf.ctx.pending_foreground);
            need_icons |= std::mem::take(&mut surf.ctx.pending_icons);
            need_disp |= std::mem::take(&mut surf.ctx.pending_display_change);
            surf.ctx.pending_edge_surface = None;
            if std::mem::take(&mut surf.ctx.pointer_moved)
                && let Some((px, _)) = surf.ctx.pointer
            {
                surf.animator.set_hover(Some(px));
            }
            if std::mem::take(&mut surf.ctx.pointer_left) {
                surf.animator.set_hover(None);
            }
            if let Some(item_idx) = surf.ctx.clicked_item.take() {
                clicks.push((idx, item_idx));
            }
            if let Some((rx, ry)) = surf.ctx.right_click.take() {
                right_clicks.push((idx, rx, ry));
            }
        }
        if let Some(menu_idx) = self.menu_surface {
            let backdrop = self.surfaces[menu_idx].glass_backdrop();
            if let Some(action) = self.menu.poll(&self.glass, &self.overlay, &backdrop)? {
                self.apply_menu_action(action)?;
            }
            if !self.menu.is_open() {
                self.menu_surface = None;
            }
        }
        for (_, item_idx) in clicks {
            if let Some(id) = self.model.items().get(item_idx).map(|i| i.app_id.clone()) {
                self.open_or_focus_item(&id);
            }
        }
        for (surf_idx, rx, ry) in right_clicks {
            self.open_context_menu(surf_idx, rx, ry)?;
        }
        if need_disp {
            self.rebuild_displays(self.displays_mode)?;
        }
        if need_win {
            self.sync_windows()?;
        }
        if need_icons && self.icons.drain_ready() {
            self.rebuild_all_atlases_and_render("icons")?;
        }
        if need_fg {
            for idx in 0..self.surfaces.len() {
                if self.surfaces[idx]
                    .recapture(&self.gpu, self.options.tier)
                    .is_ok()
                {
                    self.capture_count += 1;
                    self.render_surface(idx, "recapture")?;
                }
            }
            let captures = self.capture_count;
            self.handle.update(|s| s.capture_count = captures);
        }
        self.drain_ipc_commands()?;
        self.advance_animations()
    }

    fn drain_ipc_commands(&mut self) -> Result<(), String> {
        for cmd in self.handle.take_commands() {
            match cmd {
                DockCommand::SetTheme(mode) => self.apply_theme(mode)?,
                DockCommand::SetHideMode(mode) => self.set_hide_mode(mode),
                DockCommand::SetMagnification(en) => self.set_magnification(en)?,
                DockCommand::SetDisplays(d) => self.rebuild_displays(d)?,
                DockCommand::OpenSettings => self.launch_builtin(DockAction::Settings),
                DockCommand::Refresh => {
                    for idx in 0..self.surfaces.len() {
                        self.surfaces[idx].recapture(&self.gpu, self.options.tier)?;
                        self.capture_count += 1;
                        self.render_surface(idx, "refresh")?;
                    }
                    let captures = self.capture_count;
                    self.handle.update(|s| s.capture_count = captures);
                }
                DockCommand::Quit => {
                    self.quit = true;
                    if let Some(hwnd) = self.primary_hwnd() {
                        // SAFETY: Closes primary Dock window to exit cleanly.
                        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                    }
                }
            }
        }
        Ok(())
    }

    fn advance_animations(&mut self) -> Result<Option<Duration>, String> {
        let vis_wake = self.update_visibility();
        let now = Instant::now();
        let dt = self
            .last_step
            .map(|p| {
                now.saturating_duration_since(p)
                    .as_secs_f32()
                    .clamp(0.001, 0.05)
            })
            .unwrap_or(1.0 / 120.0);
        let items = self.model.items().to_vec();
        let mut any_animating = false;
        for idx in 0..self.surfaces.len() {
            let spec = self.surfaces[idx].spec.clone();
            let was_moving = self.surfaces[idx].animator.is_animating();
            let moving = self.surfaces[idx].animator.step(
                &items,
                dt,
                spec.dpi,
                surface::to_ui_rect(spec.monitor),
                surface::to_ui_rect(spec.work),
                self.dark,
            );
            if moving || was_moving {
                self.surfaces[idx].recompute_scene(&items, self.dark)?;
                self.render_surface(idx, "anim")?;
            }
            any_animating |= moving;
        }
        if any_animating {
            self.last_step = Some(now);
            self.handle.update(|s| s.idle = false);
            Ok(Some(self.frame_interval))
        } else {
            self.last_step = None;
            self.handle.update(|s| s.idle = true);
            Ok(vis_wake)
        }
    }
}
