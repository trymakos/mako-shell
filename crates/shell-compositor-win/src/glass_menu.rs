//! Floating `WDA_NONE` Liquid Glass context menu rendered with the Dock's own DComp + HLSL glass.
//!
//! Provenance: anchored strictly to resting `pill_rect.y` per `tidal-glass-liquid-ui` rules and
//! adapted from `X:\Projects\mako\shell\platform-windows\src\glass_menu.rs` at `bd5419d`.

use std::mem::size_of;

use shell_domain::{DockMenuAction, GlassMenuEntry};
use shell_ui::{GlassMenuLayout, ScreenRect, compute_menu_layout, render_menu_overlay};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetWindowLongPtrW, HTCLIENT, HTTRANSPARENT, IDC_ARROW, LoadCursorW, RegisterClassExW, SW_HIDE,
    SW_SHOW, SWP_NOZORDER, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    WA_INACTIVE, WM_ACTIVATE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCHITTEST,
    WNDCLASSEXW, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use crate::dcomp::{DCompContext, DCompWindowSurface};
use crate::glass::{GlassBackdrop, GlassRenderer};
use crate::overlay::OverlayRenderer;

const MENU_CLASS: windows::core::PCWSTR = w!("MakoShellGlassMenu");
const WM_MOUSELEAVE: u32 = 0x02A3;

struct MenuWndState {
    layout: GlassMenuLayout,
    hovered: Option<usize>,
    clicked_action: Option<DockMenuAction>,
    dismissed: bool,
    tracking_leave: bool,
}

/// Manages one reusable floating Liquid Glass context menu window on the UI thread.
pub(crate) struct GlassMenuHost {
    hwnd: HWND,
    surface: DCompWindowSurface,
    state: Box<MenuWndState>,
    open: bool,
    dark: bool,
    last_hovered: Option<usize>,
    font_bytes: Option<Vec<u8>>,
}

impl GlassMenuHost {
    pub(crate) fn new(dcomp: &DCompContext) -> Result<Self, String> {
        let hwnd = create_menu_window()?;
        let surface = dcomp
            .create_surface(hwnd, 64, 64)
            .ok_or_else(|| "glass menu DComp surface failed".to_owned())?;
        let dummy = compute_menu_layout(&[], 0, 0, ScreenRect::new(0, 0, 1920, 1080), 1.0);
        let mut state = Box::new(MenuWndState {
            layout: dummy,
            hovered: None,
            clicked_action: None,
            dismissed: false,
            tracking_leave: false,
        });
        // SAFETY: `state` is heap-boxed and lives until `Drop` clears `GWLP_USERDATA`.
        unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                state.as_mut() as *mut MenuWndState as isize,
            );
        }
        let font_bytes = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf").ok();
        Ok(Self {
            hwnd,
            surface,
            state,
            open: false,
            dark: true,
            last_hovered: None,
            font_bytes,
        })
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn is_open(&self) -> bool {
        self.open
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open(
        &mut self,
        glass: &GlassRenderer,
        overlay: &OverlayRenderer,
        entries: &[GlassMenuEntry],
        anchor_x: i32,
        rest_pill_top_y: i32,
        monitor: ScreenRect,
        scale: f32,
        dark: bool,
        backdrop: &GlassBackdrop<'_>,
    ) -> Result<(), String> {
        let layout = compute_menu_layout(entries, anchor_x, rest_pill_top_y, monitor, scale);
        self.state.layout = layout.clone();
        self.state.hovered = None;
        self.state.clicked_action = None;
        self.state.dismissed = false;
        self.state.tracking_leave = false;
        self.dark = dark;
        self.last_hovered = None;
        self.open = true;

        // SAFETY: Positions the floating menu above the Dock's resting pill top.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                layout.window.x,
                layout.window.y,
                layout.window.width,
                layout.window.height,
                SWP_NOZORDER,
            );
        }
        self.render(glass, overlay, backdrop)?;
        // SAFETY: Shows and activates the popup so Escape and outside clicks dismiss cleanly.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
        }
        Ok(())
    }

    pub(crate) fn close(&mut self) {
        if !self.open {
            return;
        }
        self.open = false;
        self.state.dismissed = false;
        self.state.hovered = None;
        self.state.clicked_action = None;
        self.last_hovered = None;
        // SAFETY: Hides the reusable popup window without destroying its DComp surface.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    /// Processes hover redraws, clicks, and outside-click dismissal. Returns any chosen action.
    pub(crate) fn poll(
        &mut self,
        glass: &GlassRenderer,
        overlay: &OverlayRenderer,
        backdrop: &GlassBackdrop<'_>,
    ) -> Result<Option<DockMenuAction>, String> {
        if !self.open {
            return Ok(None);
        }
        if let Some(action) = self.state.clicked_action.take() {
            self.close();
            return Ok(Some(action));
        }
        if self.state.dismissed {
            self.close();
            return Ok(None);
        }
        if self.state.hovered != self.last_hovered {
            self.last_hovered = self.state.hovered;
            self.render(glass, overlay, backdrop)?;
        }
        Ok(None)
    }

    fn render(
        &mut self,
        glass: &GlassRenderer,
        overlay: &OverlayRenderer,
        backdrop: &GlassBackdrop<'_>,
    ) -> Result<(), String> {
        glass.draw_menu(&mut self.surface, &self.state.layout, self.dark, backdrop)?;
        let bmp = render_menu_overlay(
            &self.state.layout,
            self.state.hovered,
            self.dark,
            self.font_bytes.as_deref(),
        );
        overlay.draw_bitmap(&self.surface, &bmp)?;
        self.surface
            .present(1)
            .map_err(|e| format!("glass menu present: {e}"))
    }
}

impl Drop for GlassMenuHost {
    fn drop(&mut self) {
        // SAFETY: Clears user data pointer before destroying the popup window.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn low_word(v: isize) -> i32 {
    (v as u16 as i16) as i32
}

fn high_word(v: isize) -> i32 {
    ((v >> 16) as u16 as i16) as i32
}

unsafe extern "system" fn menu_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Pointer installed by UI thread and cleared before drop.
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut MenuWndState;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *ptr };
    match msg {
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: low_word(lparam.0),
                y: high_word(lparam.0),
            };
            // SAFETY: Converts screen point to menu client coords.
            let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
            let inside = state.layout.inside_pill(pt.x as f32, pt.y as f32);
            LRESULT(if inside {
                HTCLIENT as isize
            } else {
                HTTRANSPARENT as isize
            })
        }
        WM_MOUSEMOVE => {
            let x = low_word(lparam.0) as f32;
            let y = high_word(lparam.0) as f32;
            state.hovered = state.layout.hit_row(x, y);
            if !state.tracking_leave {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: `track` is a valid local struct.
                if unsafe { TrackMouseEvent(&mut track) }.is_ok() {
                    state.tracking_leave = true;
                }
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            state.hovered = None;
            state.tracking_leave = false;
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = low_word(lparam.0) as f32;
            let y = high_word(lparam.0) as f32;
            if let Some(idx) = state.layout.hit_row(x, y)
                && let Some(action) = state.layout.rows[idx].entry.action.clone()
            {
                state.clicked_action = Some(action);
            } else {
                state.dismissed = true;
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 == VK_ESCAPE.0 as usize {
                state.dismissed = true;
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_ACTIVATE => {
            if (wparam.0 & 0xFFFF) == WA_INACTIVE as usize {
                state.dismissed = true;
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn create_menu_window() -> Result<HWND, String> {
    // SAFETY: Standard module/cursor/class registration for the floating glass menu.
    let hmodule =
        unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(menu_wnd_proc),
        hInstance: hmodule.into(),
        hCursor: cursor,
        lpszClassName: MENU_CLASS,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&class);
    }
    let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP;
    // SAFETY: Creates hidden `WDA_NONE` popup window owned by UI thread.
    unsafe {
        CreateWindowExW(
            ex,
            MENU_CLASS,
            w!("Mako Glass Menu"),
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
    .map_err(|e| format!("CreateWindowExW menu: {e}"))
}
