//! Event-driven Win32 top-level window tracker, fullscreen/coverage probes, and window actions.
//!
//! Provenance: adapted from `X:\Projects\mako\shell\platform-windows\src\tracker.rs` at `bd5419d`.

use std::ffi::c_void;
use std::mem::size_of;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

use shell_domain::{
    DisplayRect, MonitorSpec, WindowId, WindowInfo, is_fullscreen_rect, normalize_app_id,
};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EnumWindows, GW_OWNER, GWL_EXSTYLE,
    GWL_STYLE, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    OBJID_WINDOW, PostMessageW, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_CLOSE, WS_CAPTION, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP,
    WS_SYSMENU, WS_THICKFRAME,
};
use windows::core::{BOOL, PWSTR};

/// Posted to the UI thread when any top-level window changes state.
pub(crate) const WM_APP_WINDOWS_CHANGED: u32 = WM_APP + 10;
/// Posted to the UI thread when the foreground window changes (triggers backdrop recapture).
pub(crate) const WM_APP_FOREGROUND_CHANGED: u32 = WM_APP + 11;

static TRACKER_HWND: AtomicIsize = AtomicIsize::new(0);
static WINDOWS_NOTIFY_PENDING: AtomicBool = AtomicBool::new(false);

const IGNORED_CLASSES: &[&str] = &[
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Progman",
    "WorkerW",
    "MakoDesktopWindow",
    "MakoShellB5Dock",
    "MakoShellGlassMenu",
    "MakoShellEdgeTrigger",
    "MakoShellDockWindow",
    "Windows.UI.Core.CoreWindow",
    "ApplicationManager_DesktopShellWindow",
    "XamlExplorerHostIslandWindow",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "EdgeUiInputTopWndClass",
    "NativeHWNDHost",
    "#32768",
    "#32770",
    "DropDown",
    "SysShadow",
    "tooltips_class32",
    "MSCTFIME UI",
    "IME",
];

fn class_name_of(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: Queries the Win32 class name into a fixed local buffer.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn title_of(hwnd: HWND) -> String {
    // SAFETY: Queries text length of a live window.
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; len as usize + 1];
    // SAFETY: Writes at most `buf.len()` UTF-16 code units.
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if copied <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..copied as usize])
}

fn exec_path_of(hwnd: HWND) -> String {
    let mut pid = 0u32;
    // SAFETY: Reads owning PID of a live window.
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return String::new();
    }
    // SAFETY: Limited read-only query handle closed immediately below.
    let Ok(proc_handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return String::new();
    };
    let mut buf = vec![0u16; 512];
    let mut len = buf.len() as u32;
    // SAFETY: Writes full Win32 executable path into `buf`.
    let ok = unsafe {
        QueryFullProcessImageNameW(
            proc_handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    // SAFETY: Balances `OpenProcess`.
    unsafe {
        let _ = CloseHandle(proc_handle);
    }
    if ok.is_ok() && len > 0 {
        String::from_utf16_lossy(&buf[..len as usize])
    } else {
        String::new()
    }
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: Queries `DWMWA_CLOAKED` into a stack `u32`.
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    hr.is_ok() && cloaked != 0
}

fn is_floating_widget(style: u32, ex_style: u32) -> bool {
    if (ex_style & WS_EX_TOPMOST.0) == 0 {
        return false;
    }
    let frame_mask =
        WS_CAPTION.0 | WS_THICKFRAME.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0 | WS_SYSMENU.0;
    let chrome_mask = WS_CAPTION.0 | WS_THICKFRAME.0 | WS_SYSMENU.0;
    let min_max_mask = WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;
    let bare_popup = (style & WS_POPUP.0) != 0 && (style & frame_mask) == 0;
    let chromeless = (style & chrome_mask) == 0;
    let captionless_popup = (style & WS_POPUP.0) != 0 && (style & WS_CAPTION.0) != WS_CAPTION.0;
    let non_minimizable = (style & min_max_mask) == 0 && (style & WS_THICKFRAME.0) != 0;
    bare_popup || chromeless || captionless_popup || non_minimizable
}

fn is_eligible(hwnd: HWND) -> bool {
    // SAFETY: Read-only window property queries.
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        return false;
    }
    let class = class_name_of(hwnd);
    if IGNORED_CLASSES
        .iter()
        .any(|c| class.eq_ignore_ascii_case(c))
    {
        return false;
    }
    let lower = class.to_ascii_lowercase();
    if lower.contains("popup") || lower.contains("tooltip") || lower.contains("menu") {
        return false;
    }
    // SAFETY: Read-only style queries.
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } as u32;
    let ex_style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
    let is_app = (ex_style & WS_EX_APPWINDOW.0) != 0;
    if !is_app {
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 || (ex_style & WS_EX_NOACTIVATE.0) != 0 {
            return false;
        }
        if is_floating_widget(style, ex_style) {
            return false;
        }
        // SAFETY: Queries owner HWND.
        if let Ok(owner) = unsafe { GetWindow(hwnd, GW_OWNER) }
            && !owner.0.is_null()
            && unsafe { IsWindowVisible(owner) }.as_bool()
        {
            return false;
        }
    }
    !is_cloaked(hwnd)
}

struct EnumCtx<'a> {
    monitors: &'a [(HMONITOR, MonitorSpec)],
    foreground: HWND,
    out: Vec<WindowInfo>,
}

/// Enumerates all eligible running top-level windows across all monitors.
pub(crate) fn enumerate_windows(monitors: &[(HMONITOR, MonitorSpec)]) -> Vec<WindowInfo> {
    // SAFETY: Queries the current foreground window handle.
    let foreground = unsafe { GetForegroundWindow() };
    let mut ctx = EnumCtx {
        monitors,
        foreground,
        out: Vec::new(),
    };
    // SAFETY: `enum_win_proc` writes into `ctx` strictly during this synchronous call.
    let _ = unsafe {
        EnumWindows(
            Some(enum_win_proc),
            LPARAM(&mut ctx as *mut EnumCtx as isize),
        )
    };
    ctx.out
}

unsafe extern "system" fn enum_win_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut EnumCtx<'_>) };
    if !is_eligible(hwnd) {
        return BOOL(1);
    }
    let exec_path = exec_path_of(hwnd);
    let title = title_of(hwnd);
    if exec_path.is_empty() && title.is_empty() {
        return BOOL(1);
    }
    let app_id = if !exec_path.is_empty() {
        normalize_app_id(&exec_path)
    } else {
        normalize_app_id(&title)
    };
    if app_id.is_empty() || app_id == "mako-shell" {
        return BOOL(1);
    }
    // SAFETY: Queries monitor and iconic state for a live window.
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let monitor_id = ctx
        .monitors
        .iter()
        .find(|(h, _)| *h == hmon)
        .map(|(_, spec)| spec.id.clone())
        .unwrap_or_default();
    let is_minimized = unsafe { IsIconic(hwnd) }.as_bool();
    ctx.out.push(WindowInfo {
        id: WindowId(hwnd.0 as u64),
        app_id,
        title,
        exec_path,
        monitor_id,
        is_minimized,
        is_focused: hwnd == ctx.foreground,
    });
    BOOL(1)
}

/// Clears the coalescing flag right before scanning windows on the UI thread.
pub(crate) fn clear_windows_notify_flag() {
    WINDOWS_NOTIFY_PENDING.store(false, Ordering::Release);
}

/// Returns `true` if the current foreground window fills `monitor` completely.
pub(crate) fn is_foreground_fullscreen_on(monitor: DisplayRect) -> bool {
    // SAFETY: Read-only query of foreground window and its bounds.
    let fg = unsafe { GetForegroundWindow() };
    if fg.0.is_null() || !is_eligible(fg) {
        return false;
    }
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(fg, &mut rect) }.is_err() {
        return false;
    }
    is_fullscreen_rect(
        DisplayRect::new(
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        ),
        monitor,
    )
}

struct CoverCtx<'a> {
    pill: DisplayRect,
    ignore: &'a [HWND],
    covered: bool,
}

/// Returns `true` if any visible normal app window overlaps `pill_screen`.
pub(crate) fn is_dock_covered(pill_screen: DisplayRect, ignore: &[HWND]) -> bool {
    let mut ctx = CoverCtx {
        pill: pill_screen,
        ignore,
        covered: false,
    };
    // SAFETY: Synchronous enumeration over top-level windows.
    let _ = unsafe { EnumWindows(Some(cover_proc), LPARAM(&mut ctx as *mut CoverCtx as isize)) };
    ctx.covered
}

unsafe extern "system" fn cover_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut CoverCtx<'_>) };
    if ctx.ignore.contains(&hwnd) || !is_eligible(hwnd) {
        return BOOL(1);
    }
    // SAFETY: Read-only state and bounds query.
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return BOOL(1);
    }
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() {
        let r = DisplayRect::new(
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        );
        if r.intersects(ctx.pill) {
            ctx.covered = true;
            return BOOL(0);
        }
    }
    BOOL(1)
}

/// Restores (if minimized) and activates `id`.
pub(crate) fn activate_window(id: WindowId) {
    let hwnd = HWND(id.0 as *mut c_void);
    if hwnd.0.is_null() {
        return;
    }
    // SAFETY: Standard Win32 activation of an external application window.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        } else {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = BringWindowToTop(hwnd);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Politely asks every open window of an app to close via `WM_CLOSE`.
pub(crate) fn close_app_windows(windows: &[WindowInfo]) {
    for win in windows {
        let hwnd = HWND(win.id.0 as *mut c_void);
        if !hwnd.0.is_null() {
            // SAFETY: Posts standard `WM_CLOSE` to the target app window.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
}

/// Launches an arbitrary executable path detached from the shell.
pub(crate) fn launch_exec_path(exec_path: &str) -> Result<String, String> {
    if exec_path.trim().is_empty() {
        return Err("empty executable path".into());
    }
    let child = Command::new(exec_path)
        .spawn()
        .map_err(|e| format!("spawn {exec_path}: {e}"))?;
    Ok(format!("launched {exec_path} (pid {})", child.id()))
}

/// Owns out-of-context WinEvent hooks for zero-polling window tracking.
pub(crate) struct WinEventHooks {
    hooks: Vec<HWINEVENTHOOK>,
}

impl WinEventHooks {
    pub(crate) fn install(notify_hwnd: HWND) -> Self {
        TRACKER_HWND.store(notify_hwnd.0 as isize, Ordering::Release);
        WINDOWS_NOTIFY_PENDING.store(false, Ordering::Release);
        let ranges = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ];
        let mut hooks = Vec::new();
        for (min_ev, max_ev) in ranges {
            // SAFETY: Static callback posting lightweight messages to `TRACKER_HWND`.
            let hook = unsafe {
                SetWinEventHook(
                    min_ev,
                    max_ev,
                    None,
                    Some(win_event_cb),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            if !hook.0.is_null() {
                hooks.push(hook);
            }
        }
        Self { hooks }
    }
}

impl Drop for WinEventHooks {
    fn drop(&mut self) {
        TRACKER_HWND.store(0, Ordering::Release);
        for hook in self.hooks.drain(..) {
            // SAFETY: Removes each hook installed by `install`.
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
    }
}

unsafe extern "system" fn win_event_cb(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if event != EVENT_SYSTEM_FOREGROUND && id_object != OBJID_WINDOW.0 {
        return;
    }
    let raw = TRACKER_HWND.load(Ordering::Acquire);
    if raw == 0 {
        return;
    }
    let target = HWND(raw as *mut c_void);
    if event == EVENT_SYSTEM_FOREGROUND {
        // SAFETY: Lightweight notification posted to the UI thread.
        let _ = unsafe {
            PostMessageW(
                Some(target),
                WM_APP_FOREGROUND_CHANGED,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }
    if matches!(
        event,
        EVENT_SYSTEM_FOREGROUND
            | EVENT_SYSTEM_MINIMIZESTART
            | EVENT_SYSTEM_MINIMIZEEND
            | EVENT_OBJECT_SHOW
            | EVENT_OBJECT_HIDE
            | EVENT_OBJECT_DESTROY
            | EVENT_OBJECT_CLOAKED
            | EVENT_OBJECT_UNCLOAKED
            | EVENT_OBJECT_NAMECHANGE
    ) && WINDOWS_NOTIFY_PENDING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        // SAFETY: Coalesced notification posted to the UI thread.
        let _ = unsafe { PostMessageW(Some(target), WM_APP_WINDOWS_CHANGED, WPARAM(0), LPARAM(0)) };
    }
}
