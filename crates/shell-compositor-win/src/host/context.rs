//! Win32 top-level window, WndProc and monitor/theme queries for the Dock.
//!
//! The window is a topmost, non-activating tool window with
//! `WS_EX_NOREDIRECTIONBITMAP`, so DirectComposition presents per-pixel alpha
//! without a GDI redirection surface. Hit testing returns `HTTRANSPARENT`
//! outside the glass pill; the Dock stays `WDA_NONE`.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MONITORINFOEXW,
    MonitorFromWindow, ScreenToClient,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EVENT_SYSTEM_FOREGROUND,
    GWLP_USERDATA, GetMessageW, GetWindowLongPtrW, HTCLIENT, HTTRANSPARENT, IDC_ARROW, LoadCursorW,
    MSG, PostMessageW, PostQuitMessage, RegisterClassExW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
    WINEVENT_OUTOFCONTEXT, WM_APP, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use shell_domain::DockAction;
use shell_ui::{DockLayout, ScreenRect, hit_test};

pub(crate) const DOCK_CLASS: windows::core::PCWSTR = w!("MakoShellB5Dock");
/// `WM_MOUSELEAVE` is in Win32_UI_Controls in windows-rs; that feature is not
/// otherwise needed, so keep the documented message number local.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Private message posted by the foreground WinEvent hook.
const REFRESH_MESSAGE: u32 = WM_APP + 2;
static DOCK_HWND: AtomicIsize = AtomicIsize::new(0);

pub(crate) struct MonitorInfo {
    pub handle: HMONITOR,
    pub monitor: ScreenRect,
    pub work: ScreenRect,
}

pub(crate) struct WindowContext {
    pub layout: DockLayout,
    pub hovered: Option<DockAction>,
    pub pressed: Option<DockAction>,
    pub pending_action: Option<DockAction>,
    pub pending_refresh: bool,
    pub quit: bool,
    tracking_leave: bool,
}

impl WindowContext {
    pub fn new(layout: DockLayout) -> Self {
        Self {
            layout,
            hovered: None,
            pressed: None,
            pending_action: None,
            pending_refresh: false,
            quit: false,
            tracking_leave: false,
        }
    }

    pub fn set_layout(&mut self, layout: DockLayout) {
        self.layout = layout;
        self.hovered = None;
        self.pressed = None;
        self.tracking_leave = false;
    }
}

pub(crate) fn inside_pill(layout: &DockLayout, x: f32, y: f32) -> bool {
    let pill = layout.pill;
    x >= pill.x && x < pill.right() && y >= pill.y && y < pill.bottom()
}

fn low_word(value: isize) -> i32 {
    (value as u16 as i16) as i32
}

fn high_word(value: isize) -> i32 {
    ((value >> 16) as u16 as i16) as i32
}

fn mouse_point(lparam: isize) -> (f32, f32) {
    (low_word(lparam) as f32, high_word(lparam) as f32)
}

pub(crate) unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: The pointer is installed by the UI thread after window creation
    // and cleared before the context is dropped. Messages before installation
    // (or after clearing) fall through to `DefWindowProcW`.
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowContext;
    if pointer.is_null() {
        // SAFETY: Default handling of a live window message.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: `pointer` points at the UI thread's live `WindowContext` for the
    // duration of the message loop; only this thread runs WndProc.
    let context = unsafe { &mut *pointer };
    match msg {
        WM_NCHITTEST => {
            let mut point = POINT {
                x: low_word(lparam.0),
                y: high_word(lparam.0),
            };
            // SAFETY: Converts the screen point to this window's client space.
            let _ = unsafe { ScreenToClient(hwnd, &mut point) };
            let inside = inside_pill(&context.layout, point.x as f32, point.y as f32);
            LRESULT(if inside {
                HTCLIENT as isize
            } else {
                HTTRANSPARENT as isize
            })
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_point(lparam.0);
            context.hovered = hit_test(&context.layout, x, y);
            if !context.tracking_leave {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: `track` is a live local; failure simply means no leave
                // message, in which case the next move outside the pill clears hover.
                if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
                    context.tracking_leave = true;
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            context.hovered = None;
            context.tracking_leave = false;
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_point(lparam.0);
            context.pressed = hit_test(&context.layout, x, y);
            if context.pressed.is_some() {
                // SAFETY: Captures the pointer while the button is held so the
                // release reaches this window even outside the pill.
                unsafe {
                    let _ = SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_point(lparam.0);
            let hit = hit_test(&context.layout, x, y);
            if context.pressed.is_some() && context.pressed == hit {
                context.pending_action = hit;
            }
            context.pressed = None;
            // SAFETY: Balanced with SetCapture in WM_LBUTTONDOWN.
            unsafe {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE => {
            // SAFETY: Closes this live top-level window; WM_DESTROY follows.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            context.quit = true;
            // SAFETY: Ends the UI thread's GetMessageW loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        REFRESH_MESSAGE => {
            context.pending_refresh = true;
            LRESULT(0)
        }
        _ => {
            // SAFETY: Default handling of a live window message.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

/// Create the hidden top-level Dock window. It is positioned later, after the
/// monitor, DPI and resolved theme are known.
pub(crate) fn create_window() -> Result<HWND, String> {
    // SAFETY: Fetches the current module handle for the window class.
    let hmodule =
        unsafe { GetModuleHandleW(None) }.map_err(|error| format!("GetModuleHandleW: {error}"))?;
    // SAFETY: Loads the standard system arrow cursor.
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: windows::Win32::UI::WindowsAndMessaging::CS_HREDRAW
            | windows::Win32::UI::WindowsAndMessaging::CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hmodule.into(),
        hCursor: cursor,
        lpszClassName: DOCK_CLASS,
        ..Default::default()
    };
    // SAFETY: Registers the class once. A second registration in the same
    // process returns zero; the existing class is identical.
    unsafe {
        RegisterClassExW(&class);
    }
    let ex_style: WINDOW_EX_STYLE =
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
    // SAFETY: Creates a top-level popup with the registered class; the window
    // starts hidden and is owned by this UI thread.
    unsafe {
        CreateWindowExW(
            ex_style,
            DOCK_CLASS,
            w!("Mako Shell"),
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
    .map_err(|error| format!("CreateWindowExW: {error}"))
}

pub(crate) fn install_context(hwnd: HWND, context: *mut WindowContext) {
    DOCK_HWND.store(hwnd.0 as isize, Ordering::Release);
    // SAFETY: `context` lives on the UI thread's stack for the whole message
    // loop; nothing else dereferences it.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, context as isize);
    }
}

pub(crate) fn clear_context(hwnd: HWND) {
    DOCK_HWND.store(0, Ordering::Release);
    // SAFETY: Clears the pointer before the context is dropped.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
}

// SAFETY: Out-of-context WinEvent callbacks run on this UI thread's message
// loop; the callback only reads an atomic HWND and posts one message.
unsafe extern "system" fn foreground_changed(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    let raw = DOCK_HWND.load(Ordering::Acquire);
    if raw != 0 {
        // SAFETY: The HWND was published by the UI thread; a shutdown race only
        // makes PostMessage fail harmlessly.
        let _ = unsafe {
            PostMessageW(
                Some(HWND(raw as *mut c_void)),
                REFRESH_MESSAGE,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }
}

/// Install an event-driven foreground hook so a new app in front of the Dock
/// triggers one recapture. No timer or continuous frame request is involved.
pub(crate) fn install_foreground_hook() -> Option<HWINEVENTHOOK> {
    // SAFETY: The callback is static and only posts to DOCK_HWND. The hook is
    // removed with `uninstall_foreground_hook` before the window is destroyed.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    (!hook.0.is_null()).then_some(hook)
}

pub(crate) fn uninstall_foreground_hook(hook: HWINEVENTHOOK) {
    // SAFETY: `hook` came from `install_foreground_hook` and is removed once.
    unsafe {
        let _ = UnhookWinEvent(hook);
    }
}

pub(crate) fn set_position(hwnd: HWND, layout: &DockLayout) -> Result<(), String> {
    // SAFETY: Moves the live window without activating it. The window is still
    // hidden here; `ShowWindow` later makes it visible on the same position.
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            layout.window.x,
            layout.window.y,
            layout.window.width,
            layout.window.height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    }
    .map_err(|error| format!("SetWindowPos: {error}"))
}

pub(crate) fn show_window(hwnd: HWND) {
    // SAFETY: Shows the already-positioned top-level window without activating.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

pub(crate) fn monitor_info(hwnd: HWND) -> Result<MonitorInfo, String> {
    // SAFETY: Uses the live window to choose its monitor.
    let handle = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` has the expected size in `cbSize` and lives through the call.
    let ok =
        unsafe { GetMonitorInfoW(handle, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO) };
    if !ok.as_bool() {
        return Err("GetMonitorInfoW failed".to_owned());
    }
    let m = info.monitorInfo.rcMonitor;
    let w = info.monitorInfo.rcWork;
    Ok(MonitorInfo {
        handle,
        monitor: ScreenRect::new(m.left, m.top, m.right - m.left, m.bottom - m.top),
        work: ScreenRect::new(w.left, w.top, w.right - w.left, w.bottom - w.top),
    })
}

pub(crate) fn dpi_for(hwnd: HWND) -> u32 {
    // SAFETY: Queries the DPI of a live window.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 { 96 } else { dpi }
}

/// Read `AppsUseLightTheme` from the current user's Personalize key.
pub(crate) fn system_prefers_dark() -> bool {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let mut value = 1u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: Reads one DWORD into a live local; the key/value strings are static.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    result == ERROR_SUCCESS && value == 0
}

/// Pump a message and dispatch it. Returns false on WM_QUIT or an error.
pub(crate) fn pump_once() -> bool {
    let mut message = MSG::default();
    // SAFETY: Blocking wait on the UI thread's message queue; no timer or frame
    // loop is involved. The wake message is posted by `DockHandle::post`.
    let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
    if result.0 == 0 || result.0 == -1 {
        return false;
    }
    // SAFETY: Standard translation/dispatch of a message retrieved just above.
    unsafe {
        let _ = TranslateMessage(&message);
        DispatchMessageW(&message);
    }
    message.message != WM_DESTROY
}
