use serde::{Deserialize, Serialize};

/// The user's choice for the shell's appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    /// Follow the Windows app theme at the time the shell starts.
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "system" | "auto" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// Where the resolved appearance came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppearanceSource {
    UserChoice,
    OperatingSystem,
}

impl AppearanceSource {
    pub const fn label(self) -> &'static str {
        match self {
            Self::UserChoice => "user",
            Self::OperatingSystem => "os",
        }
    }
}

/// The appearance the compositor should draw with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedTheme {
    pub preference: ThemePreference,
    pub dark: bool,
    pub source: AppearanceSource,
}

/// Resolve a user preference against the current Windows app theme.
pub const fn resolve_dark(preference: ThemePreference, system_dark: bool) -> ResolvedTheme {
    match preference {
        ThemePreference::System => ResolvedTheme {
            preference,
            dark: system_dark,
            source: AppearanceSource::OperatingSystem,
        },
        ThemePreference::Light => ResolvedTheme {
            preference,
            dark: false,
            source: AppearanceSource::UserChoice,
        },
        ThemePreference::Dark => ResolvedTheme {
            preference,
            dark: true,
            source: AppearanceSource::UserChoice,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_choices_override_the_os() {
        assert!(resolve_dark(ThemePreference::Dark, false).dark);
        assert!(!resolve_dark(ThemePreference::Light, true).dark);
        let forced = resolve_dark(ThemePreference::Dark, false);
        assert_eq!(forced.source, AppearanceSource::UserChoice);
    }

    #[test]
    fn system_follows_the_os() {
        assert!(resolve_dark(ThemePreference::System, true).dark);
        assert!(!resolve_dark(ThemePreference::System, false).dark);
        assert_eq!(
            resolve_dark(ThemePreference::System, true).source,
            AppearanceSource::OperatingSystem
        );
    }

    #[test]
    fn preference_parsing_is_strict_about_unknown_values() {
        assert_eq!(ThemePreference::parse("dark"), Some(ThemePreference::Dark));
        assert_eq!(
            ThemePreference::parse("LIGHT"),
            Some(ThemePreference::Light)
        );
        assert_eq!(
            ThemePreference::parse("auto"),
            Some(ThemePreference::System)
        );
        assert_eq!(ThemePreference::parse("sepia"), None);
        assert_eq!(ThemePreference::Dark.label(), "dark");
    }
}
