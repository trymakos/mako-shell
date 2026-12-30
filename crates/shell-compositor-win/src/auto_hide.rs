//! Thin bottom-edge pointer trigger strip for auto-hide Dock reveal (0% CPU at rest).
//!
//! Provenance: adapted from `X:\Projects\mako\shell\platform-windows\src\dock_edge.rs` at `bd5419d`.

use std::ffi::c_void;
use std::mem::size_of;

use shell_domain::DisplayRect;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetCursorPos, GetWindowLongPtrW,
    PostMessageW, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_APP, WM_MOUSEMOVE, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

const EDGE_CLASS: windows::core::PCWSTR = w!("MakoShellEdgeTrigger");
/// Posted to the main Dock HWND (`WPARAM = surface_index`) when the pointer touches the edge strip.
pub(crate) const WM_APP_EDGE_TRIGGER: u32 = WM_APP + 14;

struct EdgeTarget {
    notify_hwnd: isize,
    surface_index: usize,
}

/// Invisible 2-px bottom-edge strip shown only when auto-hide wants edge reveal (never in fullscreen).
pub(crate) struct EdgeTriggerWindow {
    hwnd: HWND,
    _target: Box<EdgeTarget>,
    visible: bool,
}

impl EdgeTriggerWindow {
    pub(crate) fn new(notify_hwnd: HWND, surface_index: usize) -> Result<Self, String> {
        let hwnd = create_edge_window()?;
        let mut target = Box::new(EdgeTarget {
            notify_hwnd: notify_hwnd.0 as isize,
            surface_index,
        });
        // SAFETY: `target` is heap-boxed and lives until `Drop` clears `GWLP_USERDATA`.
        unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                target.as_mut() as *mut EdgeTarget as isize,
            );
        }
        Ok(Self {
            hwnd,
            _target: target,
            visible: false,
        })
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn sync(&mut self, monitor: DisplayRect, wanted: bool) {
        if !wanted {
            if self.visible {
                self.visible = false;
                // SAFETY: Hides the edge strip cleanly (e.g. during fullscreen games).
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
            }
            return;
        }
        let strip_h = 2;
        // SAFETY: Positions 2-px strip along the monitor's bottom edge without activating.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                monitor.x,
                monitor.bottom() - strip_h,
                monitor.width,
                strip_h,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
        if !self.visible {
            self.visible = true;
            // SAFETY: Shows the strip non-activating so it never steals focus.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }
}

impl Drop for EdgeTriggerWindow {
    fn drop(&mut self) {
        // SAFETY: Clears user data pointer before destroying the window.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Reads the current physical cursor position in desktop coordinates (event-driven only).
pub(crate) fn cursor_screen_pos() -> Option<(i32, i32)> {
    let mut pt = POINT::default();
    // SAFETY: Queries current cursor coordinates into a stack `POINT`.
    unsafe { GetCursorPos(&mut pt) }.ok()?;
    Some((pt.x, pt.y))
}

unsafe extern "system" fn edge_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_MOUSEMOVE {
        // SAFETY: Pointer installed on UI thread and cleared before drop.
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const EdgeTarget;
        if !ptr.is_null() {
            let target = unsafe { &*ptr };
            if target.notify_hwnd != 0 {
                // SAFETY: Posts wake notification to the UI thread's main Dock HWND.
                let _ = unsafe {
                    PostMessageW(
                        Some(HWND(target.notify_hwnd as *mut c_void)),
                        WM_APP_EDGE_TRIGGER,
                        WPARAM(target.surface_index),
                        LPARAM(0),
                    )
                };
            }
        }
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn create_edge_window() -> Result<HWND, String> {
    // SAFETY: Standard class registration & hidden layered tool window creation.
    let hmodule =
        unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(edge_wnd_proc),
        hInstance: hmodule.into(),
        lpszClassName: EDGE_CLASS,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&class);
    }
    let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
    // SAFETY: Creates hidden 1x1 layered popup; alpha=1 (hit-testable invisible) is set via SetLayeredWindowAttributes.
    let hwnd = unsafe {
        CreateWindowExW(
            ex,
            EDGE_CLASS,
            w!("Mako Edge Trigger"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(hmodule.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW edge: {e}"))?;
    // SAFETY: Sets near-zero constant alpha (`1`) so the strip is invisible yet receives mouse hits.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetLayeredWindowAttributes(
            hwnd,
            windows::Win32::Foundation::COLORREF(0),
            1,
            windows::Win32::UI::WindowsAndMessaging::LWA_ALPHA,
        );
    }
    Ok(hwnd)
}
