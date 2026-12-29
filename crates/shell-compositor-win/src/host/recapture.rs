//! On-demand backdrop recapture, kept separate so every `.rs` stays under
//! the 500-line workspace limit.

use std::time::Duration;

use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::{
    SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
};

use crate::blur::{Backdrop as BlurSource, GlassBlur};
use crate::capture;
use crate::glass::BLUR_DIPS;
use crate::logging::log;

use super::{App, render_frame};

/// Re-capture the desktop behind the Dock and rebuild the blurred backdrop.
///
/// WGC and DXGI would otherwise capture the Dock's own visible pixels and feed
/// them back into the glass. The window is excluded only for the duration of
/// this capture and returned to `WDA_NONE` immediately afterwards; at rest the
/// Dock is always `WDA_NONE`.
pub(super) fn recapture(app: &mut App) -> Result<(), String> {
    // SAFETY: Both calls target our own top-level window and a valid DWM query.
    let _ = unsafe { SetWindowDisplayAffinity(app.hwnd, WDA_EXCLUDEFROMCAPTURE) };
    let _ = unsafe { DwmFlush() };
    std::thread::sleep(Duration::from_millis(40));
    let outcome =
        capture::capture_backdrop(&app.gpu, app.monitor, app.layout.monitor, app.options.tier);
    // SAFETY: Always restore the resting WDA_NONE state, even if capture failed.
    let _ = unsafe { SetWindowDisplayAffinity(app.hwnd, WDA_NONE) };
    let _ = unsafe { DwmFlush() };
    log("recapture: WDA_EXCLUDEFROMCAPTURE for capture, restored WDA_NONE");
    let outcome = outcome?;
    for line in &outcome.tried {
        log(&format!("recapture: attempted {line}"));
    }
    let mut blur = GlassBlur::new(app.gpu.device(), outcome.backdrop.size)
        .map_err(|error| format!("glass blur setup: {error}"))?;
    let turn = app.capture_count as u32 + 1;
    let blurred = blur.of(
        app.gpu.context(),
        &BlurSource {
            view: &outcome.backdrop.srv,
            size: outcome.backdrop.size,
            used: outcome.backdrop.size,
            turn,
        },
        BLUR_DIPS * app.layout.scale,
    );
    app.backdrop = outcome.backdrop;
    app._blur = blur;
    app.blurred = blurred;
    app.capture_count += 1;
    let tier = app.backdrop.tier.label().to_owned();
    let detail = app.backdrop.detail.clone();
    let count = app.capture_count;
    app.handle.update(move |status| {
        status.tier = tier;
        status.capture_detail = detail;
        status.capture_count = count;
    });
    log(&format!(
        "recapture: tier={} capture_count={count}",
        app.backdrop.tier.label()
    ));
    render_frame(app, "recapture")
}
