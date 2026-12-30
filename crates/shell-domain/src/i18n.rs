//! Shell-local i18n catalog for user-facing Dock strings (EN-US and PT-BR).
//!
//! No user-facing string is hardcoded in layout, menu builders or compositor code.

/// Supported UI locales for `mako-shell`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShellLocale {
    #[default]
    EnUs,
    PtBr,
}

/// Complete user-facing strings used by the Dock and its Liquid Glass context menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DockStrings {
    pub files: &'static str,
    pub settings: &'static str,
    pub terminal: &'static str,
    pub notes: &'static str,
    pub open: &'static str,
    pub keep_in_dock: &'static str,
    pub remove_from_dock: &'static str,
    pub quit: &'static str,
    pub turn_hiding_on: &'static str,
    pub turn_hiding_off: &'static str,
    pub turn_magnification_on: &'static str,
    pub turn_magnification_off: &'static str,
    pub dock_settings: &'static str,
}

pub const EN_US: DockStrings = DockStrings {
    files: "Files",
    settings: "Settings",
    terminal: "Terminal",
    notes: "Notes",
    open: "Open",
    keep_in_dock: "Keep in Dock",
    remove_from_dock: "Remove from Dock",
    quit: "Quit",
    turn_hiding_on: "Turn Hiding On",
    turn_hiding_off: "Turn Hiding Off",
    turn_magnification_on: "Turn Magnification On",
    turn_magnification_off: "Turn Magnification Off",
    dock_settings: "Dock Settings…",
};

pub const PT_BR: DockStrings = DockStrings {
    files: "Arquivos",
    settings: "Ajustes",
    terminal: "Terminal",
    notes: "Notas",
    open: "Abrir",
    keep_in_dock: "Manter no Dock",
    remove_from_dock: "Remover do Dock",
    quit: "Encerrar",
    turn_hiding_on: "Ativar Ocultação Automática",
    turn_hiding_off: "Desativar Ocultação Automática",
    turn_magnification_on: "Ativar Ampliação",
    turn_magnification_off: "Desativar Ampliação",
    dock_settings: "Ajustes do Dock…",
};

impl DockStrings {
    pub const fn for_locale(locale: ShellLocale) -> &'static Self {
        match locale {
            ShellLocale::EnUs => &EN_US,
            ShellLocale::PtBr => &PT_BR,
        }
    }
}
