//! Per-surface Win32 Dock window, WndProc, hit-testing, and system theme query.

use std::mem::size_of;

use shell_ui::{DockHit, DockScene, hit_test_scene};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetWindowLongPtrW, HTCLIENT, HTTRANSPARENT, IDC_ARROW, LoadCursorW, PostQuitMessage,
    RegisterClassExW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_ERASEBKGND, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST, WM_RBUTTONUP,
    WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};
use windows::core::w;

use crate::auto_hide::WM_APP_EDGE_TRIGGER;
use crate::tracker::{WM_APP_FOREGROUND_CHANGED, WM_APP_WINDOWS_CHANGED};
use crate::win_icons::WM_APP_ICON_READY;

pub(crate) const DOCK_CLASS: windows::core::PCWSTR = w!("MakoShellB5Dock");
const WM_MOUSELEAVE: u32 = 0x02A3;

pub(crate) struct WindowContext {
    pub scene: DockScene,
    pub pointer: Option<(f32, f32)>,
    pub pointer_moved: bool,
    pub pointer_left: bool,
    pub pressed_item: Option<usize>,
    pub clicked_item: Option<usize>,
    pub right_click: Option<(f32, f32)>,
    pub pending_windows: bool,
    pub pending_foreground: bool,
    pub pending_icons: bool,
    pub pending_edge_surface: Option<usize>,
    pub pending_display_change: bool,
    pub quit: bool,
    tracking_leave: bool,
}

impl WindowContext {
    pub(crate) fn new(scene: DockScene) -> Self {
        Self {
            scene,
            pointer: None,
            pointer_moved: false,
            pointer_left: false,
            pressed_item: None,
            clicked_item: None,
            right_click: None,
            pending_windows: false,
            pending_foreground: false,
            pending_icons: false,
            pending_edge_surface: None,
            pending_display_change: false,
            quit: false,
            tracking_leave: false,
        }
    }

    pub(crate) fn set_scene(&mut self, scene: DockScene) {
        self.scene = scene;
    }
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

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Pointer installed by UI thread and cleared before drop.
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowContext;
    if pointer.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let context = unsafe { &mut *pointer };
    match msg {
        WM_NCHITTEST => {
            let mut point = POINT {
                x: low_word(lparam.0),
                y: high_word(lparam.0),
            };
            // SAFETY: Converts screen point to window client space.
            let _ = unsafe { ScreenToClient(hwnd, &mut point) };
            let hit = hit_test_scene(&context.scene, point.x as f32, point.y as f32);
            LRESULT(if hit != DockHit::None {
                HTCLIENT as isize
            } else {
                HTTRANSPARENT as isize
            })
        }
        WM_MOUSEMOVE => {
            let pt = mouse_point(lparam.0);
            context.pointer = Some(pt);
            context.pointer_moved = true;
            if !context.tracking_leave {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: `track` is a valid local struct.
                if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
                    context.tracking_leave = true;
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            context.pointer = None;
            context.pointer_left = true;
            context.tracking_leave = false;
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_point(lparam.0);
            context.pressed_item = match hit_test_scene(&context.scene, x, y) {
                DockHit::Item(idx) => Some(idx),
                _ => None,
            };
            if context.pressed_item.is_some() {
                // SAFETY: Captures pointer while mouse button is held.
                unsafe {
                    let _ = SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_point(lparam.0);
            let hit = match hit_test_scene(&context.scene, x, y) {
                DockHit::Item(idx) => Some(idx),
                _ => None,
            };
            if context.pressed_item.is_some() && context.pressed_item == hit {
                context.clicked_item = hit;
            }
            context.pressed_item = None;
            // SAFETY: Balanced with `SetCapture` in `WM_LBUTTONDOWN`.
            unsafe {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            context.right_click = Some(mouse_point(lparam.0));
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            context.pending_display_change = true;
            LRESULT(0)
        }
        WM_APP_WINDOWS_CHANGED => {
            context.pending_windows = true;
            LRESULT(0)
        }
        WM_APP_FOREGROUND_CHANGED => {
            context.pending_foreground = true;
            LRESULT(0)
        }
        WM_APP_ICON_READY => {
            context.pending_icons = true;
            LRESULT(0)
        }
        WM_APP_EDGE_TRIGGER => {
            context.pending_edge_surface = Some(wparam.0);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE => {
            // SAFETY: Closes this top-level window.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            context.quit = true;
            // SAFETY: Ends the UI thread message loop.
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub(crate) fn create_window() -> Result<HWND, String> {
    // SAFETY: Standard class registration & hidden layered-free DComp popup creation.
    let hmodule =
        unsafe { GetModuleHandleW(None) }.map_err(|error| format!("GetModuleHandleW: {error}"))?;
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hmodule.into(),
        hCursor: cursor,
        lpszClassName: DOCK_CLASS,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&class);
    }
    let ex_style: WINDOW_EX_STYLE =
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
    // SAFETY: Creates top-level popup owned by this UI thread; stays `WDA_NONE`.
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
    // SAFETY: `context` is heap-boxed and cleared before drop.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, context as isize);
    }
}

pub(crate) fn clear_context(hwnd: HWND) {
    // SAFETY: Clears pointer before `WindowContext` is dropped.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
}

pub(crate) fn set_position(hwnd: HWND, scene: &DockScene) -> Result<(), String> {
    // SAFETY: Moves/resizes Dock window without activating.
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            scene.window.x,
            scene.window.y,
            scene.window.width,
            scene.window.height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    }
    .map_err(|error| format!("SetWindowPos: {error}"))
}

pub(crate) fn show_window(hwnd: HWND) {
    // SAFETY: Shows window without stealing foreground focus.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

/// Reads `AppsUseLightTheme` from `HKCU\...\Personalize`.
pub(crate) fn system_prefers_dark() -> bool {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    let mut value = 1u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: Reads one registry DWORD into a live local.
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
