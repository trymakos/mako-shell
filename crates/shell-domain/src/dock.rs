//! Pure Dock application model: pinned apps, running window tracking, and separator state.
//!
//! Provenance: adapted from `X:\Projects\mako\shell\shell-core\src\dock.rs` at `bd5419d`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::action::DockAction;
use crate::i18n::{DockStrings, ShellLocale};

/// Opaque OS window handle (`HWND` cast to `u64` on Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WindowId(pub u64);

/// Snapshot of one eligible top-level OS window reported by the platform tracker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub id: WindowId,
    pub app_id: String,
    pub title: String,
    pub exec_path: String,
    pub monitor_id: String,
    pub is_minimized: bool,
    pub is_focused: bool,
}

/// One application entry displayed in the Dock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockItem {
    pub app_id: String,
    pub display_name: String,
    pub exec_path: String,
    pub pinned: bool,
    pub windows: Vec<WindowInfo>,
    pub is_focused: bool,
    pub builtin: Option<DockAction>,
}

impl DockItem {
    pub fn is_running(&self) -> bool {
        !self.windows.is_empty()
    }

    /// Preferred window to focus when clicking this Dock icon.
    pub fn primary_window(&self) -> Option<&WindowInfo> {
        self.windows
            .iter()
            .find(|w| w.is_focused)
            .or_else(|| self.windows.iter().find(|w| !w.is_minimized))
            .or_else(|| self.windows.first())
    }
}

/// Normalizes an executable path or identifier into a stable lowercase `app_id`.
pub fn normalize_app_id(exec_or_id: &str) -> String {
    let trimmed = exec_or_id.trim().trim_matches('"');
    let file = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    let stem = match file.rsplit_once('.') {
        Some((stem, ext))
            if matches!(
                ext.to_ascii_lowercase().as_str(),
                "exe" | "lnk" | "appref-ms" | "url"
            ) =>
        {
            stem
        }
        _ => file,
    };
    stem.to_ascii_lowercase()
}

/// Produces a clean display label from an executable path when no explicit label exists.
pub fn display_name_from_path(exec_path: &str) -> String {
    let trimmed = exec_path.trim().trim_matches('"');
    let file = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed);
    let stem = match file.rsplit_once('.') {
        Some((stem, ext)) if ext.eq_ignore_ascii_case("exe") => stem,
        _ => file,
    };
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Manages pinned applications and dynamically merges live tracked OS windows.
#[derive(Debug, Clone)]
pub struct DockModel {
    items: Vec<DockItem>,
}

impl DockModel {
    /// Creates the default Dock pins matching the B5 slice, bound to real Windows executables
    /// so running Explorer/Settings/Terminal/Notepad windows associate with their pinned icons.
    pub fn default_pins(locale: ShellLocale) -> Self {
        let t = DockStrings::for_locale(locale);
        let items = vec![
            DockItem {
                app_id: "explorer".into(),
                display_name: t.files.into(),
                exec_path: r"C:\Windows\explorer.exe".into(),
                pinned: true,
                windows: Vec::new(),
                is_focused: false,
                builtin: Some(DockAction::Files),
            },
            DockItem {
                app_id: "mako-settings".into(),
                display_name: t.settings.into(),
                exec_path: "mako-settings.exe".into(),
                pinned: true,
                windows: Vec::new(),
                is_focused: false,
                builtin: Some(DockAction::Settings),
            },
            DockItem {
                app_id: "windowsterminal".into(),
                display_name: t.terminal.into(),
                exec_path: "wt.exe".into(),
                pinned: true,
                windows: Vec::new(),
                is_focused: false,
                builtin: Some(DockAction::Terminal),
            },
            DockItem {
                app_id: "notepad".into(),
                display_name: t.notes.into(),
                exec_path: r"C:\Windows\System32\notepad.exe".into(),
                pinned: true,
                windows: Vec::new(),
                is_focused: false,
                builtin: Some(DockAction::Notes),
            },
        ];
        Self { items }
    }

    pub fn items(&self) -> &[DockItem] {
        &self.items
    }

    pub fn pinned_count(&self) -> usize {
        self.items.iter().take_while(|item| item.pinned).count()
    }

    pub fn has_separator(&self) -> bool {
        let pinned = self.pinned_count();
        pinned > 0 && pinned < self.items.len()
    }

    pub fn item_by_app_id(&self, app_id: &str) -> Option<&DockItem> {
        self.items.iter().find(|item| item.app_id == app_id)
    }

    /// Reconciles live OS windows into pinned items and trailing unpinned running items.
    ///
    /// When `filter_monitor` is `Some(id)`, unpinned items only appear if they have at least
    /// one window on that display; pinned items always stay visible.
    pub fn sync_windows(&mut self, windows: &[WindowInfo], filter_monitor: Option<&str>) {
        let mut grouped: HashMap<String, Vec<WindowInfo>> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for win in windows {
            if let Some(target_mon) = filter_monitor
                && win.monitor_id != target_mon
            {
                continue;
            }
            let key = alias_app_id(&win.app_id);
            if !grouped.contains_key(&key) {
                order.push(key.clone());
            }
            grouped.entry(key).or_default().push(win.clone());
        }

        // Update existing pinned & previously-seen unpinned items in place to keep stable order.
        for item in &mut self.items {
            if let Some(wins) = grouped.remove(&item.app_id) {
                if item.exec_path.is_empty()
                    && let Some(first) = wins.first()
                {
                    item.exec_path = first.exec_path.clone();
                }
                item.is_focused = wins.iter().any(|w| w.is_focused);
                item.windows = wins;
            } else {
                item.windows.clear();
                item.is_focused = false;
            }
        }
        // Drop unpinned items that no longer have open windows.
        self.items
            .retain(|item| item.pinned || !item.windows.is_empty());

        // Append newly discovered unpinned running apps in stable discovery order.
        for key in order {
            if let Some(wins) = grouped.remove(&key) {
                let first = &wins[0];
                let display_name = if !first.exec_path.is_empty() {
                    display_name_from_path(&first.exec_path)
                } else {
                    first.title.clone()
                };
                let is_focused = wins.iter().any(|w| w.is_focused);
                self.items.push(DockItem {
                    app_id: key,
                    display_name,
                    exec_path: first.exec_path.clone(),
                    pinned: false,
                    windows: wins,
                    is_focused,
                    builtin: None,
                });
            }
        }
        self.sort_pinned_first();
    }

    /// Toggles pin state for `app_id`. Returns `true` when the model changed.
    pub fn toggle_pin(&mut self, app_id: &str) -> bool {
        let Some(idx) = self.items.iter().position(|item| item.app_id == app_id) else {
            return false;
        };
        let was_pinned = self.items[idx].pinned;
        self.items[idx].pinned = !was_pinned;
        if was_pinned && !self.items[idx].is_running() {
            self.items.remove(idx);
        } else {
            self.sort_pinned_first();
        }
        true
    }

    fn sort_pinned_first(&mut self) {
        let mut pinned = Vec::with_capacity(self.items.len());
        let mut running = Vec::new();
        for item in self.items.drain(..) {
            if item.pinned {
                pinned.push(item);
            } else {
                running.push(item);
            }
        }
        self.items = pinned;
        self.items.extend(running);
    }
}

/// Normalizes common Windows aliases onto their canonical pinned app IDs.
fn alias_app_id(app_id: &str) -> String {
    match app_id {
        "wt" | "windowsterminal" | "cmd" | "powershell" | "pwsh" => "windowsterminal".into(),
        "mako-settings" | "mako-settings-validator" => "mako-settings".into(),
        other => other.to_owned(),
    }
}
