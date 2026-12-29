//! Thread-safe handle shared between the Dock UI thread and the IPC server.
//!
//! Commands are pushed to a queue and the UI thread is woken with one private
//! `WM_APP` message. Status updates are published under a mutex + condvar, so
//! the control client can wait for an applied change instead of guessing.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use shell_domain::ThemePreference;
use shell_ipc::{ShellStatus, StatusSize, default_pipe_name};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub(crate) const WAKE_MESSAGE: u32 = WM_APP + 1;

#[derive(Debug, Clone)]
pub(crate) enum DockCommand {
    SetTheme(ThemePreference),
    OpenSettings,
    Refresh,
    Quit,
}

struct State {
    status: ShellStatus,
    commands: VecDeque<DockCommand>,
}

struct Shared {
    state: Mutex<State>,
    cv: Condvar,
    hwnd: AtomicIsize,
    started: Instant,
}

/// Cloneable control handle for the running Dock.
#[derive(Clone)]
pub struct DockHandle {
    shared: Arc<Shared>,
}

impl DockHandle {
    pub(crate) fn new() -> Self {
        let status = ShellStatus {
            pid: std::process::id(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            tier: "none".to_owned(),
            requested_tier: "auto".to_owned(),
            capture_detail: String::new(),
            theme: ThemePreference::System,
            dark: false,
            renderer: "D3D11 + DirectComposition + HLSL".to_owned(),
            adapter: String::new(),
            canvas: StatusSize::default(),
            surface: StatusSize::default(),
            dpi: 96,
            present_count: 0,
            capture_count: 0,
            idle: false,
            wda: "WDA_NONE".to_owned(),
            settings_launch: "not requested".to_owned(),
            ready: false,
            exited: false,
            theme_generation: 0,
            settings_generation: 0,
            uptime_ms: 0,
            pipe: default_pipe_name(),
            last_error: None,
        };
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    status,
                    commands: VecDeque::new(),
                }),
                cv: Condvar::new(),
                hwnd: AtomicIsize::new(0),
                started: Instant::now(),
            }),
        }
    }

    pub fn status(&self) -> ShellStatus {
        let guard = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut status = guard.status.clone();
        status.uptime_ms = self.shared.started.elapsed().as_millis() as u64;
        status
    }

    pub(crate) fn set_hwnd(&self, hwnd: isize) {
        self.shared.hwnd.store(hwnd, Ordering::Release);
    }

    pub(crate) fn clear_hwnd(&self) {
        self.shared.hwnd.store(0, Ordering::Release);
    }

    fn post(&self, command: DockCommand) -> Result<(), String> {
        let hwnd = {
            let mut state = self
                .shared
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if state.status.exited {
                return Err("mako-shell has exited".to_owned());
            }
            state.commands.push_back(command);
            self.shared.hwnd.load(Ordering::Acquire)
        };
        if hwnd != 0 {
            // SAFETY: The handle was published by the UI thread for this shared
            // instance; a lost race during shutdown makes PostMessage fail.
            let _ = unsafe {
                PostMessageW(
                    Some(HWND(hwnd as *mut c_void)),
                    WAKE_MESSAGE,
                    WPARAM(0),
                    LPARAM(0),
                )
            };
        }
        Ok(())
    }

    pub(crate) fn take_commands(&self) -> Vec<DockCommand> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.commands.drain(..).collect()
    }

    pub(crate) fn update(&self, change: impl FnOnce(&mut ShellStatus)) {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        change(&mut state.status);
        self.shared.cv.notify_all();
    }

    pub(crate) fn fail(&self, error: impl Into<String>) {
        let message = error.into();
        self.update(|status| {
            status.ready = false;
            status.last_error = Some(message);
        });
    }

    pub(crate) fn mark_exited(&self) {
        self.clear_hwnd();
        self.update(|status| {
            status.exited = true;
            status.idle = true;
        });
    }

    /// Wait until `ready` is set, or the UI thread failed/exited.
    pub fn wait_ready(&self, timeout: Duration) -> Result<ShellStatus, String> {
        let deadline = Instant::now() + timeout;
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            if state.status.ready {
                let mut status = state.status.clone();
                status.uptime_ms = self.shared.started.elapsed().as_millis() as u64;
                return Ok(status);
            }
            if state.status.exited {
                return Err(state
                    .status
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "mako-shell exited before it became ready".to_owned()));
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("timed out waiting for mako-shell to become ready".to_owned());
            }
            let (next, _) = self
                .shared
                .cv
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(PoisonError::into_inner);
            state = next;
        }
    }

    fn wait_for(
        &self,
        timeout: Duration,
        test: impl Fn(&ShellStatus) -> bool,
    ) -> Result<ShellStatus, String> {
        let deadline = Instant::now() + timeout;
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            if test(&state.status) {
                let mut status = state.status.clone();
                status.uptime_ms = self.shared.started.elapsed().as_millis() as u64;
                return Ok(status);
            }
            if state.status.exited {
                return Err(state
                    .status
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "mako-shell exited".to_owned()));
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("timed out waiting for the Dock to apply the request".to_owned());
            }
            let (next, _) = self
                .shared
                .cv
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(PoisonError::into_inner);
            state = next;
        }
    }

    /// Apply a theme mode and wait until the Dock has applied it live.
    pub fn set_theme(&self, mode: ThemePreference) -> Result<ShellStatus, String> {
        let before = self.status().theme_generation;
        self.post(DockCommand::SetTheme(mode))?;
        self.wait_for(Duration::from_secs(5), |status| {
            status.theme == mode && status.theme_generation > before
        })
    }

    /// Ask the Dock to redraw from its current backdrop and wait for the frame.
    pub fn refresh(&self) -> Result<ShellStatus, String> {
        let before = self.status().present_count;
        self.post(DockCommand::Refresh)?;
        self.wait_for(Duration::from_secs(5), |status| {
            status.present_count > before
        })
    }

    /// Launch Settings from the Dock and report the outcome (success or not).
    pub fn open_settings(&self) -> Result<String, String> {
        let before = self.status().settings_generation;
        self.post(DockCommand::OpenSettings)?;
        let status = self.wait_for(Duration::from_secs(6), |status| {
            status.settings_generation > before
        })?;
        if status.settings_launch.starts_with("failed") {
            Err(status.settings_launch)
        } else {
            Ok(status.settings_launch)
        }
    }

    /// Ask the Dock to quit and wait for the UI thread to exit.
    pub fn quit(&self, timeout: Duration) -> Result<(), String> {
        if self.status().exited {
            return Ok(());
        }
        self.post(DockCommand::Quit)?;
        self.wait_for(timeout, |status| status.exited).map(|_| ())
    }
}
