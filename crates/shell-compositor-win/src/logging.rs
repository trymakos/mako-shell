//! Small append-only log for the shell slice.
//!
//! Lines go to stderr and to `%LOCALAPPDATA%\MakoShellB5\shell.log` so that a
//! GUI launch and a measurement run both leave evidence. Logging is synchronous
//! and only happens on startup, input changes, IPC commands and frames.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static LOG: OnceLock<Mutex<Option<File>>> = OnceLock::new();

fn log_path() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("MakoShellB5").join("shell.log")
}

fn file() -> &'static Mutex<Option<File>> {
    LOG.get_or_init(|| {
        let path = log_path();
        let _ = fs::create_dir_all(path.parent().unwrap_or(&path));
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        Mutex::new(file)
    })
}

/// Append one timestamped line to stderr and the log file.
pub fn log(message: &str) {
    let elapsed = START.get_or_init(Instant::now).elapsed().as_millis();
    let line = format!("[{elapsed:>8}ms pid={}] {message}", std::process::id());
    eprintln!("mako-shell: {line}");
    if let Ok(mut guard) = file().lock()
        && let Some(file) = guard.as_mut()
    {
        let _ = writeln!(file, "{line}");
        let _ = file.flush();
    }
}
