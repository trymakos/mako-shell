//! Dock user actions, Liquid Glass context menu dispatch, theme/config/display updates.

use shell_domain::{
    DockAction, DockDisplays, DockHideMode, DockMenuAction, DockStrings, ThemePreference,
    build_dock_menu, build_item_menu, resolve_dark, target_displays,
};
use shell_ui::{DockHit, hit_test_scene};

use crate::launch;
use crate::logging::log;
use crate::monitors::enumerate_monitors;
use crate::tracker::{activate_window, close_app_windows, launch_exec_path};

use super::app::MultiDockApp;
use super::context;
use super::surface::DockSurface;

impl MultiDockApp {
    pub(crate) fn open_or_focus_item(&mut self, app_id: &str) {
        let Some(item) = self.model.item_by_app_id(app_id).cloned() else {
            return;
        };
        if let Some(win) = item.primary_window() {
            activate_window(win.id);
            return;
        }
        if let Some(builtin) = item.builtin {
            self.launch_builtin(builtin);
            return;
        }
        match launch_exec_path(&item.exec_path) {
            Ok(detail) => log(&format!("launch: {detail}")),
            Err(err) => log(&format!("launch failed: {err}")),
        }
    }

    pub(crate) fn launch_builtin(&mut self, action: DockAction) {
        let result = launch::perform(action, self.options.settings_exe.as_deref());
        if action == DockAction::Settings {
            self.settings_generation += 1;
        }
        let generation = self.settings_generation;
        match result {
            Ok(detail) => {
                log(&format!("action: {} -> {detail}", action.id()));
                self.handle.update(|s| {
                    s.last_error = None;
                    if action == DockAction::Settings {
                        s.settings_generation = generation;
                        s.settings_launch = detail;
                    }
                });
            }
            Err(err) => {
                log(&format!("action: {} failed: {err}", action.id()));
                let msg = format!("{} failed: {err}", action.id());
                self.handle.update(|s| {
                    s.last_error = Some(msg);
                    if action == DockAction::Settings {
                        s.settings_generation = generation;
                        s.settings_launch = format!("failed: {err}");
                    }
                });
            }
        }
    }

    pub(crate) fn open_context_menu(
        &mut self,
        surface_idx: usize,
        canvas_x: f32,
        canvas_y: f32,
    ) -> Result<(), String> {
        let hit = hit_test_scene(&self.surfaces[surface_idx].scene, canvas_x, canvas_y);
        let strings = DockStrings::for_locale(self.locale);
        let entries = match hit {
            DockHit::Item(item_idx) => match self.model.items().get(item_idx) {
                Some(item) => build_item_menu(item, strings),
                None => return Ok(()),
            },
            DockHit::PillBackground => build_dock_menu(
                self.hide_mode != DockHideMode::Never,
                self.magnification,
                strings,
            ),
            DockHit::None => return Ok(()),
        };
        // Clear Dock hover so magnified icons settle cleanly while the glass menu opens.
        self.surfaces[surface_idx].animator.set_hover(None);
        let scene = self.surfaces[surface_idx].scene.clone();
        let anchor_x = scene.window.x + canvas_x.round() as i32;
        let rest_pill_top_y = scene.window.y + scene.rest_pill.y.round() as i32;
        let backdrop = self.surfaces[surface_idx].glass_backdrop();
        self.menu.open(
            &self.glass,
            &self.overlay,
            &entries,
            anchor_x,
            rest_pill_top_y,
            scene.monitor,
            scene.scale,
            self.dark,
            &backdrop,
        )?;
        self.menu_surface = Some(surface_idx);
        Ok(())
    }

    pub(crate) fn apply_menu_action(&mut self, action: DockMenuAction) -> Result<(), String> {
        match action {
            DockMenuAction::FocusWindow(id) => activate_window(id),
            DockMenuAction::OpenOrFocus(app_id) => self.open_or_focus_item(&app_id),
            DockMenuAction::TogglePin(app_id) => {
                if self.model.toggle_pin(&app_id) {
                    self.rebuild_all_atlases_and_render("pin")?;
                }
            }
            DockMenuAction::QuitApp(app_id) => {
                if let Some(item) = self.model.item_by_app_id(&app_id) {
                    close_app_windows(&item.windows);
                }
            }
            DockMenuAction::ToggleAutoHide => {
                let next = if self.hide_mode == DockHideMode::Never {
                    DockHideMode::Always
                } else {
                    DockHideMode::Never
                };
                self.set_hide_mode(next);
            }
            DockMenuAction::ToggleMagnification => {
                self.set_magnification(!self.magnification)?;
            }
            DockMenuAction::OpenSettings => self.launch_builtin(DockAction::Settings),
        }
        Ok(())
    }

    pub(crate) fn set_hide_mode(&mut self, mode: DockHideMode) {
        self.hide_mode = mode;
        self.config_generation += 1;
        let generation = self.config_generation;
        self.handle.update(|s| {
            s.hide_mode = mode;
            s.config_generation = generation;
        });
    }

    pub(crate) fn set_magnification(&mut self, enabled: bool) -> Result<(), String> {
        self.magnification = enabled;
        for surface in &mut self.surfaces {
            surface.animator.set_magnification_enabled(enabled);
        }
        self.config_generation += 1;
        let generation = self.config_generation;
        self.handle.update(|s| {
            s.magnification = enabled;
            s.config_generation = generation;
        });
        let items = self.model.items().to_vec();
        for idx in 0..self.surfaces.len() {
            self.surfaces[idx].recompute_scene(&items, self.dark)?;
        }
        self.render_all("magnification")
    }

    pub(crate) fn apply_theme(&mut self, mode: ThemePreference) -> Result<(), String> {
        let resolved = resolve_dark(mode, context::system_prefers_dark());
        self.theme = mode;
        self.dark = resolved.dark;
        self.theme_generation += 1;
        let generation = self.theme_generation;
        self.rebuild_all_atlases_and_render("theme")?;
        let dark = self.dark;
        self.handle.update(|s| {
            s.theme = mode;
            s.dark = dark;
            s.theme_generation = generation;
        });
        Ok(())
    }

    pub(crate) fn rebuild_displays(&mut self, displays: DockDisplays) -> Result<(), String> {
        self.menu.close();
        self.displays_mode = displays;
        self.all_monitors = enumerate_monitors();
        let specs: Vec<_> = self.all_monitors.iter().map(|(_, s)| s.clone()).collect();
        let wanted = target_displays(displays, &specs);
        let primary_hwnd = self.primary_hwnd();
        while self.surfaces.len() > 1 {
            if let Some(s) = self.surfaces.pop() {
                s.destroy();
            }
        }
        for (idx, spec) in wanted.iter().enumerate() {
            if idx == 0 {
                if let Some(first) = self.surfaces.first_mut() {
                    first.spec = spec.clone();
                    first.recompute_scene(self.model.items(), self.dark)?;
                    first.recapture(&self.gpu, self.options.tier)?;
                    self.capture_count += 1;
                }
                continue;
            }
            if let Some((hmon, _)) = self.all_monitors.iter().find(|(_, m)| m.id == spec.id) {
                let (surf, _) = DockSurface::new(
                    &self.gpu,
                    &self.dcomp,
                    &self.overlay,
                    *hmon,
                    spec.clone(),
                    self.model.items(),
                    self.icons.map(),
                    self.options.tier,
                    self.dark,
                    self.magnification,
                    primary_hwnd,
                    idx,
                )?;
                context::show_window(surf.hwnd);
                self.surfaces.push(surf);
                self.capture_count += 1;
            }
        }
        self.render_all("displays")?;
        self.config_generation += 1;
        let count = self.surfaces.len();
        let generation = self.config_generation;
        self.handle.update(|s| {
            s.displays = displays;
            s.dock_count = count;
            s.config_generation = generation;
        });
        Ok(())
    }
}
