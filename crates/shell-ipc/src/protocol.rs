use serde::{Deserialize, Serialize};
use shell_domain::{DockDisplays, DockHideMode, ThemePreference};

use crate::status::ShellStatus;

/// A request accepted by the running shell's control pipe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum Request {
    #[serde(rename = "ping")]
    Ping,
    #[serde(rename = "status")]
    Status,
    #[serde(rename = "theme.get")]
    ThemeGet,
    #[serde(rename = "theme.set")]
    ThemeSet { mode: ThemePreference },
    #[serde(rename = "hide.set")]
    HideSet { mode: DockHideMode },
    #[serde(rename = "magnification.set")]
    MagnificationSet { enabled: bool },
    #[serde(rename = "displays.set")]
    DisplaysSet { displays: DockDisplays },
    #[serde(rename = "settings.open")]
    SettingsOpen,
    #[serde(rename = "refresh")]
    Refresh,
    #[serde(rename = "quit")]
    Quit,
}

/// Reply to one request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<ShellStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<ThemePreference>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl Response {
    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            theme: None,
            message: None,
        }
    }

    pub fn status(status: ShellStatus) -> Self {
        Self {
            status: Some(status),
            ..Self::ok()
        }
    }

    pub fn theme(theme: ThemePreference) -> Self {
        Self {
            theme: Some(theme),
            ..Self::ok()
        }
    }

    pub fn message(message: impl Into<String>) -> Self {
        Self {
            message: Some(message.into()),
            ..Self::ok()
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            status: None,
            theme: None,
            message: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_names_are_stable_and_documented() {
        let request = Request::ThemeSet {
            mode: ThemePreference::Light,
        };
        assert_eq!(
            serde_json::to_string(&request).expect("encode"),
            "{\"op\":\"theme.set\",\"mode\":\"light\"}"
        );
        assert_eq!(
            serde_json::from_str::<Request>("{\"op\":\"quit\"}").expect("decode"),
            Request::Quit
        );
        let hide = Request::HideSet {
            mode: DockHideMode::Always,
        };
        assert_eq!(
            serde_json::to_string(&hide).expect("encode"),
            "{\"op\":\"hide.set\",\"mode\":\"always\"}"
        );
    }

    #[test]
    fn responses_omit_absent_fields() {
        let wire = serde_json::to_string(&Response::theme(ThemePreference::Dark)).expect("encode");
        assert_eq!(wire, "{\"ok\":true,\"theme\":\"dark\"}");
        let wire = serde_json::to_string(&Response::error("unknown op")).expect("encode");
        assert!(wire.contains("\"ok\":false"));
        assert!(wire.contains("\"error\":\"unknown op\""));
        assert!(!wire.contains("status"));
    }
}
