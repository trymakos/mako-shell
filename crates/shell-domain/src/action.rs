/// A launcher action in the first Dock slice.
///
/// These are symbolic launchers, not a full application model. All of them
/// correspond to a real action the host can invoke through the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DockAction {
    Files,
    Settings,
    Terminal,
    Notes,
}

impl DockAction {
    /// Stable diagnostic name. Not user-facing text.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Settings => "settings",
            Self::Terminal => "terminal",
            Self::Notes => "notes",
        }
    }
}
