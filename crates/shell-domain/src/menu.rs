//! Pure Dock context menu entries built strictly from `DockStrings` (zero hardcoded text).
//!
//! Provenance: adapted from `X:\Projects\mako\shell\shell-ui\src\glass_menu.rs` and
//! `shell\shell-bin\src\main.rs` at `bd5419d`.

use crate::dock::{DockItem, WindowId};
use crate::i18n::DockStrings;

/// Semantic command dispatched when a user selects a Liquid Glass menu entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DockMenuAction {
    OpenOrFocus(String),
    FocusWindow(WindowId),
    TogglePin(String),
    QuitApp(String),
    ToggleAutoHide,
    ToggleMagnification,
    OpenSettings,
}

/// One row inside the Dock's floating Liquid Glass context menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlassMenuEntry {
    pub id: String,
    pub label: String,
    pub action: Option<DockMenuAction>,
    pub checked: bool,
    pub destructive: bool,
    pub enabled: bool,
    pub is_separator: bool,
}

impl GlassMenuEntry {
    pub fn action(id: impl Into<String>, label: impl Into<String>, action: DockMenuAction) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            action: Some(action),
            checked: false,
            destructive: false,
            enabled: true,
            is_separator: false,
        }
    }

    pub fn separator() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            action: None,
            checked: false,
            destructive: false,
            enabled: false,
            is_separator: true,
        }
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }
}

/// Builds the context menu for right-clicking an application icon on the Dock.
pub fn build_item_menu(item: &DockItem, t: &DockStrings) -> Vec<GlassMenuEntry> {
    let mut entries = Vec::new();
    if !item.windows.is_empty() {
        for (idx, win) in item.windows.iter().take(6).enumerate() {
            let title = if win.title.trim().is_empty() {
                item.display_name.clone()
            } else {
                truncate_label(&win.title, 34)
            };
            entries.push(
                GlassMenuEntry::action(
                    format!("win-{idx}"),
                    title,
                    DockMenuAction::FocusWindow(win.id),
                )
                .checked(win.is_focused),
            );
        }
        entries.push(GlassMenuEntry::separator());
    }

    entries.push(GlassMenuEntry::action(
        "open",
        t.open,
        DockMenuAction::OpenOrFocus(item.app_id.clone()),
    ));

    let pin_label = if item.pinned {
        t.remove_from_dock
    } else {
        t.keep_in_dock
    };
    entries.push(GlassMenuEntry::action(
        "toggle-pin",
        pin_label,
        DockMenuAction::TogglePin(item.app_id.clone()),
    ));

    if item.is_running() {
        entries.push(GlassMenuEntry::separator());
        entries.push(
            GlassMenuEntry::action("quit", t.quit, DockMenuAction::QuitApp(item.app_id.clone()))
                .destructive(true),
        );
    }

    entries
}

/// Builds the context menu for right-clicking the Dock background / separator.
pub fn build_dock_menu(
    auto_hide: bool,
    magnification: bool,
    t: &DockStrings,
) -> Vec<GlassMenuEntry> {
    vec![
        GlassMenuEntry::action(
            "toggle-hide",
            if auto_hide {
                t.turn_hiding_off
            } else {
                t.turn_hiding_on
            },
            DockMenuAction::ToggleAutoHide,
        ),
        GlassMenuEntry::action(
            "toggle-mag",
            if magnification {
                t.turn_magnification_off
            } else {
                t.turn_magnification_on
            },
            DockMenuAction::ToggleMagnification,
        ),
        GlassMenuEntry::separator(),
        GlassMenuEntry::action(
            "dock-settings",
            t.dock_settings,
            DockMenuAction::OpenSettings,
        ),
    ]
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}
