//! Settings and symbolic Dock launchers. No shell injection: every command is
//! a fixed executable plus fixed arguments, and Settings is resolved explicitly.

use std::path::{Path, PathBuf};
use std::process::Command;

use shell_domain::DockAction;

/// Find `mako-settings.exe`: explicit option, env override, or sibling of the
/// running shell (the legacy installer layout).
pub fn settings_exe(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = explicit.filter(|path| path.is_file()) {
        return Some(path.to_path_buf());
    }
    if let Some(path) = std::env::var_os("MAKO_SETTINGS_EXE").map(PathBuf::from)
        && path.is_file()
    {
        return Some(path);
    }
    let sibling = std::env::current_exe()
        .ok()?
        .parent()?
        .join("mako-settings.exe");
    sibling.is_file().then_some(sibling)
}

/// Launch one Dock action. Returns a status detail for the IPC `status` reply.
pub fn perform(action: DockAction, explicit_settings: Option<&Path>) -> Result<String, String> {
    match action {
        DockAction::Files => {
            spawn("explorer.exe", &[]).map(|()| "launched explorer.exe".to_owned())
        }
        DockAction::Terminal => spawn("wt.exe", &[])
            .or_else(|first| {
                spawn("cmd.exe", &["/C", "start", "", "cmd.exe"])
                    .map_err(|second| format!("wt.exe: {first}; cmd.exe: {second}"))
            })
            .map(|()| "launched terminal".to_owned()),
        DockAction::Notes => spawn("notepad.exe", &[]).map(|()| "launched notepad.exe".to_owned()),
        DockAction::Settings => {
            let path = settings_exe(explicit_settings).ok_or_else(|| {
                "mako-settings.exe not found next to mako-shell.exe; pass --settings-exe or set MAKO_SETTINGS_EXE".to_owned()
            })?;
            let child = Command::new(&path)
                .spawn()
                .map_err(|error| format!("launch {}: {error}", path.display()))?;
            Ok(format!(
                "launched Settings: {} (pid {})",
                path.display(),
                child.id()
            ))
        }
    }
}

fn spawn(program: &str, args: &[&str]) -> Result<(), String> {
    Command::new(program)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("{program}: {error}"))
}
