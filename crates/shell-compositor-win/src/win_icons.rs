//! Background Win32 OS application icon extractor (0% CPU when idle).
//!
//! Provenance: adapted from `X:\Projects\mako\shell\platform-windows\src\icons.rs` at `bd5419d`.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

use shell_domain::WindowId;
use shell_ui::{IconBitmap, downscale_area_premul};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Controls::{IImageList, ILD_TRANSPARENT};
use windows::Win32::UI::Shell::{
    SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_SYSICONINDEX, SHGetFileInfoW, SHGetImageList,
    SHIL_EXTRALARGE, SHIL_JUMBO,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, GetIconInfo, HICON, ICON_BIG,
    ICON_SMALL2, ICONINFO, PostMessageW, PrivateExtractIconsW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_APP, WM_GETICON,
};
use windows::core::PCWSTR;

/// Posted to the UI thread when one or more OS icons finish extracting.
pub(crate) const WM_APP_ICON_READY: u32 = WM_APP + 12;

struct IconJob {
    app_id: String,
    exec_path: String,
    window: Option<WindowId>,
}

/// Non-blocking OS icon cache backed by a sleeping worker thread.
pub(crate) struct OsIconCache {
    cache: HashMap<String, IconBitmap>,
    in_flight: HashSet<String>,
    tx: Option<Sender<IconJob>>,
    rx: Receiver<(String, IconBitmap)>,
    notify_pending: Arc<AtomicBool>,
}

impl OsIconCache {
    pub(crate) fn new(notify_hwnd: HWND) -> Self {
        let (job_tx, job_rx) = mpsc::channel::<IconJob>();
        let (done_tx, done_rx) = mpsc::channel::<(String, IconBitmap)>();
        let notify_pending = Arc::new(AtomicBool::new(false));
        let worker_pending = Arc::clone(&notify_pending);
        let hwnd_raw = notify_hwnd.0 as isize;

        let _ = std::thread::Builder::new()
            .name("mako-dock-icons".into())
            .spawn(move || {
                // SAFETY: Initializes COM STA for Shell image list queries on this worker thread.
                let com = unsafe {
                    CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
                };
                while let Ok(job) = job_rx.recv() {
                    if let Some(bmp) = extract_best_icon(&job.exec_path, job.window) {
                        let mip = downscale_area_premul(bmp, 128);
                        if done_tx.send((job.app_id, mip)).is_err() {
                            break;
                        }
                        if hwnd_raw != 0
                            && worker_pending
                                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                                .is_ok()
                        {
                            let target = HWND(hwnd_raw as *mut c_void);
                            // SAFETY: Posts coalesced icon-ready notification to UI thread.
                            if unsafe {
                                PostMessageW(Some(target), WM_APP_ICON_READY, WPARAM(0), LPARAM(0))
                            }
                            .is_err()
                            {
                                worker_pending.store(false, Ordering::Release);
                            }
                        }
                    }
                }
                if com.is_ok() {
                    // SAFETY: Balances `CoInitializeEx` on this worker thread.
                    unsafe { CoUninitialize() };
                }
            });

        Self {
            cache: HashMap::new(),
            in_flight: HashSet::new(),
            tx: Some(job_tx),
            rx: done_rx,
            notify_pending,
        }
    }

    pub(crate) fn map(&self) -> &HashMap<String, IconBitmap> {
        &self.cache
    }

    /// Requests asynchronous icon extraction for `app_id` if not already cached or queued.
    pub(crate) fn ensure_requested(
        &mut self,
        app_id: &str,
        exec_path: &str,
        window: Option<WindowId>,
    ) {
        if exec_path.is_empty() && window.is_none() {
            return;
        }
        if self.cache.contains_key(app_id) || !self.in_flight.insert(app_id.to_owned()) {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(IconJob {
                app_id: app_id.to_owned(),
                exec_path: exec_path.to_owned(),
                window,
            });
        }
    }

    /// Drains finished icons into the cache. Returns `true` when any new icon arrived.
    pub(crate) fn drain_ready(&mut self) -> bool {
        self.notify_pending.store(false, Ordering::Release);
        let mut changed = false;
        while let Ok((app_id, bmp)) = self.rx.try_recv() {
            self.in_flight.remove(&app_id);
            self.cache.insert(app_id, bmp);
            changed = true;
        }
        changed
    }
}

impl Drop for OsIconCache {
    fn drop(&mut self) {
        // Drop sender so the worker exits once any in-flight Shell query finishes without stalling shutdown.
        self.tx = None;
    }
}

struct OwnedIcon(HICON);
impl Drop for OwnedIcon {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Destroys an HICON owned exclusively by this guard.
            let _ = unsafe { DestroyIcon(self.0) };
        }
    }
}

struct OwnedBitmap(HBITMAP);
impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Deletes an HBITMAP returned by `GetIconInfo`.
            let _ = unsafe { DeleteObject(HGDIOBJ(self.0.0)) };
        }
    }
}

struct OwnedDc(HDC);
impl Drop for OwnedDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: Deletes an HDC created by `CreateCompatibleDC`.
            let _ = unsafe { DeleteDC(self.0) };
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn extract_best_icon(exec_path: &str, window: Option<WindowId>) -> Option<IconBitmap> {
    if !exec_path.is_empty() {
        if let Some(bmp) = extract_private_icon(exec_path, 256) {
            return Some(bmp);
        }
        if let Some(bmp) = extract_shell_image_list_icon(exec_path) {
            return Some(bmp);
        }
    }
    if let Some(win_id) = window
        && let Some(bmp) = extract_window_icon(win_id)
    {
        return Some(bmp);
    }
    if !exec_path.is_empty() {
        return extract_shgfi_large(exec_path);
    }
    None
}

fn extract_private_icon(exec_path: &str, size: i32) -> Option<IconBitmap> {
    let utf16: Vec<u16> = exec_path.encode_utf16().collect();
    if utf16.is_empty() || utf16.len() >= 260 {
        return None;
    }
    let mut wide = [0u16; 260];
    wide[..utf16.len()].copy_from_slice(&utf16);
    let mut icons = [HICON::default(); 1];
    let mut ids = [0u32; 1];
    // SAFETY: Extracts the primary PE icon at `size`x`size` into local arrays.
    let count = unsafe {
        PrivateExtractIconsW(
            &wide,
            0,
            size,
            size,
            Some(&mut icons),
            Some(ids.as_mut_ptr()),
            0,
        )
    };
    if count == 0 || count == u32::MAX || icons[0].is_invalid() {
        return None;
    }
    let owned = OwnedIcon(icons[0]);
    hicon_to_bitmap(owned.0)
}

fn extract_shell_image_list_icon(exec_path: &str) -> Option<IconBitmap> {
    let wide = to_wide_null(exec_path);
    let mut sfi = SHFILEINFOW::default();
    // SAFETY: Queries system icon index for `exec_path`.
    let res = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        )
    };
    if res == 0 {
        return None;
    }
    for list_id in [SHIL_JUMBO, SHIL_EXTRALARGE] {
        // SAFETY: Requests system `IImageList` COM interface on COM-initialized worker thread.
        if let Ok(list) = unsafe { SHGetImageList::<IImageList>(list_id as i32) }
            && let Ok(hicon) = unsafe { list.GetIcon(sfi.iIcon, ILD_TRANSPARENT.0) }
            && !hicon.is_invalid()
        {
            let owned = OwnedIcon(hicon);
            if let Some(bmp) = hicon_to_bitmap(owned.0) {
                return Some(bmp);
            }
        }
    }
    None
}

fn extract_shgfi_large(exec_path: &str) -> Option<IconBitmap> {
    let wide = to_wide_null(exec_path);
    let mut sfi = SHFILEINFOW::default();
    // SAFETY: Extracts standard large icon handle owned by caller.
    let res = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if res == 0 || sfi.hIcon.is_invalid() {
        return None;
    }
    let owned = OwnedIcon(sfi.hIcon);
    hicon_to_bitmap(owned.0)
}

fn extract_window_icon(win_id: WindowId) -> Option<IconBitmap> {
    let hwnd = HWND(win_id.0 as *mut c_void);
    for kind in [ICON_BIG, ICON_SMALL2] {
        let mut result = 0usize;
        // SAFETY: Bounded 80 ms timeout query so hung apps never stall the icon thread.
        let ok = unsafe {
            SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                80,
                Some(&mut result),
            )
        };
        if ok.0 != 0 && result != 0 {
            let hicon = HICON(result as *mut c_void);
            if let Some(bmp) = hicon_to_bitmap(hicon) {
                return Some(bmp);
            }
        }
    }
    for idx in [GCLP_HICON, GCLP_HICONSM] {
        // SAFETY: Read-only class icon query (borrowed HICON, not destroyed).
        let raw = unsafe { GetClassLongPtrW(hwnd, idx) };
        if raw != 0 {
            let hicon = HICON(raw as *mut c_void);
            if let Some(bmp) = hicon_to_bitmap(hicon) {
                return Some(bmp);
            }
        }
    }
    None
}

fn hicon_to_bitmap(hicon: HICON) -> Option<IconBitmap> {
    let mut info = ICONINFO::default();
    // SAFETY: Populates `hbmColor` and `hbmMask`; both are wrapped in RAII guards immediately.
    unsafe { GetIconInfo(hicon, &mut info) }.ok()?;
    let color_bmp = OwnedBitmap(info.hbmColor);
    let mask_bmp = OwnedBitmap(info.hbmMask);
    if color_bmp.0.is_invalid() {
        return None;
    }

    let mut bm = BITMAP::default();
    // SAFETY: Queries dimensions of `color_bmp`.
    let got = unsafe {
        GetObjectW(
            HGDIOBJ(color_bmp.0.0),
            size_of::<BITMAP>() as i32,
            Some((&mut bm as *mut BITMAP).cast()),
        )
    };
    if got == 0 || bm.bmWidth <= 0 || bm.bmHeight <= 0 {
        return None;
    }
    let w = bm.bmWidth as u32;
    let h = bm.bmHeight as u32;
    // SAFETY: Creates a memory DC for `GetDIBits`.
    let dc = OwnedDc(unsafe { CreateCompatibleDC(None) });
    if dc.0.is_invalid() {
        return None;
    }

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0u32; (w * h) as usize];
    // SAFETY: Copies top-down 32-bit BGRA scanlines into `pixels`.
    let lines = unsafe {
        GetDIBits(
            dc.0,
            color_bmp.0,
            0,
            h,
            Some(pixels.as_mut_ptr().cast()),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    if lines == 0 {
        return None;
    }

    let has_alpha = pixels.iter().any(|&px| (px >> 24) != 0);
    if !has_alpha && !mask_bmp.0.is_invalid() {
        let mut mask = vec![0u32; (w * h) as usize];
        // SAFETY: Reads monochrome/32-bit AND mask for legacy icons lacking an alpha channel.
        let mlines = unsafe {
            GetDIBits(
                dc.0,
                mask_bmp.0,
                0,
                h,
                Some(mask.as_mut_ptr().cast()),
                &mut bmi,
                DIB_RGB_COLORS,
            )
        };
        if mlines != 0 {
            for (px, m) in pixels.iter_mut().zip(mask.iter()) {
                let opaque = (*m & 0x00FF_FFFF) == 0;
                *px = if opaque { *px | 0xFF00_0000 } else { 0 };
            }
        }
    } else {
        // Premultiply straight-alpha BGRA for DirectComposition / D3D11 premultiplied blend.
        for px in &mut pixels {
            let a = (*px >> 24) & 0xFF;
            if a == 0 {
                *px = 0;
            } else if a < 255 {
                let r = (((*px >> 16) & 0xFF) * a + 127) / 255;
                let g = (((*px >> 8) & 0xFF) * a + 127) / 255;
                let b = ((*px & 0xFF) * a + 127) / 255;
                *px = (a << 24) | (r << 16) | (g << 8) | b;
            }
        }
    }

    if pixels.iter().all(|&px| (px >> 24) == 0) {
        return None;
    }
    Some(IconBitmap {
        width: w,
        height: h,
        pixels,
    })
}
