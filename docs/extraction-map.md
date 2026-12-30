# B5 extraction map and provenance

**Date:** 2026-12-29  
**New repository:** `trymakos/mako-shell`  
**Validated code commit:** `6a8f0bcf5ae18ba90379555daa85cf738d60f219`  
**Legacy reference:** `X:\Projects\mako` at `bd5419d5b501c191bdecd2a125db905db2422ec6` (read-only, not modified)  
**SDK pin:** `mako-core` and `mako-theme` from `trymakos/mako-sdk` at `a873865b13ebe43b0ebe3fdb54f9914e0458709a`

This is the map of what actually moved for the first Dock vertical slice, what was deliberately
not copied, and what is still legacy.

## Crate graph

```text
shell-bin (mako-shell.exe) ──> shell-compositor-win ──> shell-ui ──> shell-domain ──> mako-core@a873865
        │                               │                                └────────> mako-theme@a873865
        └──> shell-ipc ──> shell-domain
shell-ctl (mako-ctl.exe) ──> shell-ipc, interprocess
```

The pure library crates (`shell-domain`, `shell-ui`, `shell-ipc`) carry
`#![forbid(unsafe_code)]`. `shell-bin` and `shell-ctl` contain no `unsafe` blocks and no Win32
calls; the named-pipe transport uses the safe `interprocess` abstraction. Every `.rs` file is
under 500 lines.

## Moved / extracted / new

| Destination | Origin at legacy `bd5419d` | Treatment |
| --- | --- | --- |
| `crates/shell-compositor-win/src/gpu.rs` | `shell/platform-windows/src/gpu.rs` | Focused adaptation of device creation, feature levels, BGRA support, adapter description. Single UI-thread ownership; legacy shared-device/turn cache omitted. |
| `crates/shell-compositor-win/src/dcomp.rs` | `shell/platform-windows/src/dcomp.rs` | Extraction of `DCompContext`, `create_surface`, `DCompWindowSurface` backbuffer/present/resize and detach-on-drop. Frame-turn bookkeeping and waitable swap chain omitted. |
| `crates/shell-compositor-win/src/d3d.rs` | `shell/platform-windows/src/{dock_glass.rs,glass_blur.rs}` | Extraction of `Program`, `Texture`, `blob_bytes`, shader compile helpers and texture/constant-buffer setup. |
| `crates/shell-compositor-win/src/blur.rs` | `shell/platform-windows/src/glass_blur.rs` | Extraction/adaptation of the quarter-resolution separable wide blur (`GlassBlur`, `Layer`, `Pass`). Prewarm and `far` secondary blur omitted. |
| `crates/shell-compositor-win/build.rs` | `shell/platform-windows/build.rs` | Adapted FXC precompile at build time for the three shaders below; startup fallback compile is retained. |
| `crates/shell-compositor-win/src/dock_glass.hlsl` | `shell/platform-windows/src/dock_glass.hlsl` | **Byte-identical copy.** SHA-256 `1D52F8544E41502BC93D3E561CC06F92E96744A1A92AD6AE117261D0CE3B8774`. |
| `crates/shell-compositor-win/src/glass_blur.hlsl` | `shell/platform-windows/src/glass_blur.hlsl` | **Byte-identical copy.** SHA-256 `A2F6CB96DC61B49C7B1F51A877902629FC4EF3B59A3542B543B21F501E071D99`. |
| `crates/shell-compositor-win/src/glass.rs` | `shell/platform-windows/src/dock_glass.rs` (`Constants`, `Program`, `draw`, `wear`) | Adapted uniform packing and draw state for the unchanged HLSL. See "Glass fidelity" below. |
| `crates/shell-core` → `crates/shell-domain` | None copied; new code | Pure `ThemePreference`, `DockAction` and `choose_tier`; `Capabilities`/`BackdropTier`/`QualityTier` come from the pinned `mako-core`. |
| `crates/shell-ui` | New code; `mako-theme` supplies the Dock tokens | Golden Gate `DockStyle` geometry from the SDK pin; new pure layout, hit testing and CPU icon atlas. No legacy `shell-ui` file was copied. |
| `crates/shell-ipc` | New code; legacy `shell/shell-ipc` used as reference | NDJSON requests/replies, status, framing and pipe names. Not the legacy per-app enum set. Future home remains `mako-sdk`'s planned `mako-ipc`. |
| `crates/shell-compositor-win/src/overlay.rs`, `dock_ui.hlsl` | New code | Premultiplied icon-quad pass. The legacy `foreground`/`glass_menu::gpu::GlassTile` path was not extracted. |
| `crates/shell-compositor-win/src/capture/{mod,wgc,dxgi,wallpaper}.rs` | New code (same Win32/WinRT APIs as legacy; **not** a copy of the legacy workers) | One-shot WGC monitor capture, one-shot DXGI duplication, WIC-free `image`-decoded wallpaper blur source, real-attempt fallback loop using `shell_domain::choose_tier`. |
| `crates/shell-compositor-win/src/host/*` | New code | Topmost non-activating tool window, DComp surface, event-driven message loop, WinEvent foreground hook, explicit re-capture and IPC command application. |
| `crates/shell-compositor-win/src/{launch,logging}.rs` | New code | Fixed-executable launchers and append-only `%LOCALAPPDATA%\MakoShellB5\shell.log`. |
| `crates/shell-bin`, `crates/shell-ctl` | New code | Executables, CLI, named-pipe server and client. |

## Why the legacy capture worker was not copied

The legacy `dwm_capture.rs` is 4,919 lines and depends on `dock_capture` (2,416), the full
`window.rs` Dock host (139 KB), DWM-private shared-visual interop, wallpaper compositing,
window-move tracking and the menu GPU tile. Vendoring that closure would have been a copy of
most of `platform-windows`, contrary to the extraction rules.

This slice instead reuses the proven presentation and pixel pipeline (DComp surfaces, D3D11
program setup, the unchanged Dock HLSL and the wide-blur shader) and uses a compact new capture
host around the same Windows capture APIs:

- `DwmSharedVisual`: `Windows.Graphics.Capture` monitor item via `GraphicsCaptureItem`
  interop, `Direct3D11CaptureFramePool::CreateFreeThreaded`, border disabled, cursor excluded.
- `DxgiFallback`: `IDXGIOutputDuplication` of the output matching the Dock's `HMONITOR`;
  rotated outputs are refused so Auto falls through.
- `WallpaperBlur`: current wallpaper path via `SystemParametersInfoW`, decoded and resized to
  the monitor with the `image` crate; a deterministic neutral gradient is used if no wallpaper
  can be decoded (status detail says so).

The capture is a one-shot startup snapshot, plus an explicit `mako-ctl refresh`, plus one
recapture when Windows reports a foreground-window change (`SetWinEventHook`). There is no
timer, no polling loop and no continuous capture at rest. It does **not** track arbitrary
non-foreground window movement or content changes. See [the gaps](b5-status.md#remaining-gaps--not-verified).

## Glass fidelity

The two HLSL files are the legacy shaders verbatim. The surrounding setup is deliberately
smaller than the legacy Dock renderer:

- Default geometry/tokens come from `mako-theme` (`DockStyle`) plus the layout constants
  $52$ DIP canvas margin and $56$ DIP icon cell. The glass capsule radius is
  $0.77 \times \text{pill height}/2$, matching the legacy corner setting.
- Glass constants use the legacy defaults: IOR 1.52, dispersion 0.18, default 4 DIP blur,
  dark/light tint levels 0.055/0.12, 20 DIP lens width, 60 DIP bend, rim light
  `[Around, 1.0, 1.0, 1.0]`, and zero extra Dock shadow.
- The wide blur is the extracted `GlassBlur` pass at quarter resolution; its output is fed to
  the unchanged `dock_pixel` shader.
- **Not present in this slice:** adaptive luminance meter, launcher "pouring" glass, hover lens
  morph, running-app indicators, real app icon textures and `foreground` glass overlays. Icons
  are new symbolic CPU-painted artwork (Files, Settings, Terminal, Notes) shown by the new
  overlay pass.

## Window and constraint notes

- One top-level window, `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE |
  WS_EX_NOREDIRECTIONBITMAP`, `WS_POPUP`. `WM_NCHITTEST` returns `HTTRANSPARENT` outside the
  glass pill, so the transparent shadow canvas does not take clicks from what is behind it.
- The Dock is **`WDA_NONE` at rest** and in the status snapshot. During an explicit/foreground
  recapture it is temporarily `WDA_EXCLUDEFROMCAPTURE` so the capture does not feed the Dock's
  own pixels back into its glass, then immediately restored to `WDA_NONE`. This differs from
  the legacy DXGI fallback, which keeps `WDA_EXCLUDEFROMCAPTURE`; it was a deliberate choice to
  keep the resting state `WDA_NONE` and make the transient state visible in logs.
- No DWM injection, no external-process injection, no private DWM API. Capture is only for this
  shell's own compositing path.
- The Settings icon launches a sibling `mako-settings.exe` (or `--settings-exe` / env), i.e. the
  existing legacy Settings binary today. No Settings source was extracted into this repository.

## Tests and checks

- `shell-domain`: 6 tests (theme preference, resolution, capability order and forced tier).
- `shell-ipc`: 5 tests (NDJSON round-trip, framing errors, wire names, response omission, pipe names).
- `shell-ui`: 9 tests (SDK Dock tokens, centering, DPI scaling, hit testing, icon atlas, paint).
- Workspace: **20 passed, 0 failed**; `cargo clippy --workspace --all-targets -- -D warnings` clean.
- GPU/capture paths are verified by real runs and the evidence under `docs/evidence/`; they are
  not covered by headless unit tests (doing so would create real windows in tests).

## Still legacy / not started

The legacy monorepo `X:\Projects\mako` remains untouched and reference-only. Still to extract in
future blocks: menu bar (`menu_bar_window`, `menu_bar_controller`, `menu_glass_gpu`, tray/app
menus), launcher, Settings app on `mako-sdk`, Finder, Desktop, drag-to-reorder / Trash utility
slot / launch bounce, and `mako-ipc` promotion into `mako-sdk`.

---

## Dock v2 parity extraction (2026-12-30)

All six requested Dock capabilities (real OS icons, open-window tracking, macOS magnification,
Liquid Glass context menu, auto-hide, and multi-monitor) were extracted into the pure/OS split
with every `.rs` file enforced at `<= 500` lines and `#![forbid(unsafe_code)]` in pure crates
(`crates/shell-domain/tests/architecture_rules.rs`).

| Destination | Origin at legacy `bd5419d` | Responsibility |
| --- | --- | --- |
| `crates/shell-domain/src/i18n.rs` | Shell-local i18n design | EN-US & PT-BR catalog for all Dock & menu labels (zero hardcoded UI text). |
| `crates/shell-domain/src/dock.rs` | `shell/shell-core/src/dock.rs` | `DockModel`, `DockItem`, `WindowInfo`, pinned/running reconciliation, separator rule, app ID normalization. |
| `crates/shell-domain/src/visibility.rs` | `shell/shell-core/src/dock_visibility.rs` | `DockHideMode`, `DockVisibility` pure state machine (`HIDE_DELAY`, fullscreen suppression, engaged menu hold), `DockSlide` critically damped spring. |
| `crates/shell-domain/src/display.rs` | `shell/shell-core/src/display.rs` | `DockDisplays`, `DockAppsScope`, `MonitorSpec`, `target_displays`, `reconcile_docks`. |
| `crates/shell-domain/src/menu.rs` | `shell/shell-ui/src/glass_menu.rs` & `shell-bin` | `GlassMenuEntry`, `DockMenuAction`, i18n-backed item & Dock background menu builders. |
| `crates/shell-ui/src/magnify.rs` | `shell/shell-ui/src/dock_layout.rs` | Cosine-squared `magnification_curve`, `Spring1D`, `DockAnimator`, `DockScene` (resting pill + live expanding pill + upward-growing icons + running indicator dots + separator + slide offset). |
| `crates/shell-ui/src/dynamic_atlas.rs` | `shell/platform-windows/src/icons.rs` (`downscale_area_premul`) | Premultiplied BGRA `IconBitmap`, area-averaging downscaler, dynamic atlas packing real OS icons + procedural fallbacks + dot/solid sprites. |
| `crates/shell-ui/src/menu_layout.rs`, `menu_paint.rs` | `shell/shell-ui/src/glass_menu.rs` | Concentric radii, resting-pill-anchored menu placement, `fontdue` text & hover-pill software overlay. |
| `crates/shell-compositor-win/src/monitors.rs` | `shell/platform-windows/src/dock_edge.rs` | `EnumDisplayMonitors`, effective per-monitor DPI, `EnumDisplaySettingsW` refresh rate, user UI locale. |
| `crates/shell-compositor-win/src/tracker.rs` | `shell/platform-windows/src/tracker.rs` | Event-driven `SetWinEventHook` + `EnumWindows` filtering (`DWMWA_CLOAKED`, floating widgets, ignored classes), fullscreen/coverage probes, activate/close/launch actions. |
| `crates/shell-compositor-win/src/win_icons.rs` | `shell/platform-windows/src/icons.rs` | Idle-at-0% background COM STA worker (`PrivateExtractIconsW`, `SHGetImageList` JUMBO/EXTRALARGE, `WM_GETICON`, `SHGetFileInfoW`) with premultiplied BGRA extraction. |
| `crates/shell-compositor-win/src/glass_menu.rs` | `shell/platform-windows/src/glass_menu.rs` | Reusable `WDA_NONE` floating Liquid Glass menu sharing `dock_glass.hlsl` + `GlassBlur` backdrop, anchored above resting `pill_rect.y`. |
| `crates/shell-compositor-win/src/auto_hide.rs` | `shell/platform-windows/src/dock_edge.rs` | 2-px bottom-edge pointer trigger strip (hidden during fullscreen). |
| `crates/shell-compositor-win/src/host/{mod,app,actions,surface,context,shared,timer}.rs` | New v2 multi-monitor host | Shared GPU/DComp/icons across per-monitor `DockSurface`s; high-resolution waitable timer at display refresh rate while animating, blocking `GetMessageW` (0% idle) when settled. |

### Smoke & automated check record (2026-12-30)

- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: **31 passed, 0 failed** (`shell-domain` 13 incl. `architecture_rules`, `shell-ipc` 5, `shell-ui` 13).
- Live release smoke (`mako-shell.exe --theme dark --displays all`, Windows 11, 1920×1080 @ 144 Hz, AMD Radeon Graphics): `tier=DwmSharedVisual`, `wda=WDA_NONE`, `docks=1`, `tracked_apps=9` (4 pinned + 5 live apps), async real OS icon extraction finished in ~32 ms; live IPC `hide always`/`never`, `magnification off`/`on`, and `theme light`/`dark` applied on the same PID; settled 2 s window confirmed `idle=true` with `present_count` unchanged (`100 -> 100`); `mako-ctl quit` exited cleanly.
- **Not manually exercised on physical hardware in this run:** multi-monitor desktop with 2+ physical monitors attached, physical mouse hover/right-click on the glass menu, and long-duration GPU counter sampling after the new animation loop (logic covered by unit tests and `present_count` idle stasis check).
