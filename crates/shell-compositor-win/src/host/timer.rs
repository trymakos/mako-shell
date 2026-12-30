//! High-resolution waitable timer + event-driven wait loop (120+ Hz while animating, 0% at idle).
//!
//! Per `tidal-glass-liquid-ui`: never calls `DwmFlush()` after `Present`; uses a high-resolution
//! waitable timer + `MsgWaitForMultipleObjectsEx(QS_ALLINPUT)` ONLY while springs are moving or
//! a one-shot auto-hide delay is pending, then blocks on `GetMessageW` with 0% CPU/GPU at rest.

use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimerEx,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW,
    QS_ALLINPUT, TranslateMessage, WM_QUIT,
};

/// Owns a single reusable high-resolution Win32 waitable timer handle.
pub(crate) struct FrameTimer {
    handle: Option<HANDLE>,
}

impl FrameTimer {
    pub(crate) fn new() -> Self {
        // SAFETY: Creates an unnamed manual-reset high-resolution waitable timer.
        let handle = unsafe {
            CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                0x001F_0003, // TIMER_ALL_ACCESS
            )
        }
        .ok();
        Self { handle }
    }

    /// Waits for either Win32 messages OR `wait_duration` (if `Some`).
    ///
    /// When `wait_duration` is `None`, blocks strictly on `GetMessageW` (0.00% CPU at idle).
    /// Returns `Ok(true)` if the loop should continue, `Ok(false)` on `WM_QUIT`.
    pub(crate) fn wait_and_pump(&self, wait_duration: Option<Duration>) -> bool {
        let Some(delay) = wait_duration else {
            return pump_blocking();
        };
        if let Some(handle) = self.handle {
            // Relative negative 100-nanosecond intervals.
            let ticks = -((delay.as_nanos() / 100).max(1) as i64);
            // SAFETY: Arms the owned waitable timer for one-shot wakeup.
            let _ = unsafe { SetWaitableTimerEx(handle, &ticks, 0, None, None, None, 0) };
            let handles = [handle];
            // SAFETY: Blocks until either a Win32 message arrives OR the timer fires.
            let _ = unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&handles),
                    INFINITE,
                    QS_ALLINPUT,
                    windows::Win32::UI::WindowsAndMessaging::MWMO_INPUTAVAILABLE,
                )
            };
        } else {
            let ms = delay.as_millis().clamp(1, u32::MAX as u128) as u32;
            // SAFETY: Fallback when high-res timers are unavailable.
            let _ = unsafe {
                MsgWaitForMultipleObjectsEx(
                    None,
                    ms,
                    QS_ALLINPUT,
                    windows::Win32::UI::WindowsAndMessaging::MWMO_INPUTAVAILABLE,
                )
            };
        }
        let _ = WAIT_OBJECT_0;
        drain_queued_messages()
    }
}

impl Drop for FrameTimer {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            // SAFETY: Closes the timer handle created in `new`.
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }
}

fn pump_blocking() -> bool {
    let mut msg = MSG::default();
    // SAFETY: Blocks indefinitely on the UI thread message queue until an OS/IPC event arrives.
    let res = unsafe { GetMessageW(&mut msg, None, 0, 0) };
    if res.0 == 0 || res.0 == -1 {
        return false;
    }
    // SAFETY: Dispatches the message just retrieved.
    unsafe {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    // Also drain any additional coalesced messages queued behind it before rendering once.
    drain_queued_messages()
}

pub(crate) fn drain_queued_messages() -> bool {
    let mut msg = MSG::default();
    // SAFETY: Non-blocking drain of pending messages on this UI thread.
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        if msg.message == WM_QUIT {
            return false;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    true
}
