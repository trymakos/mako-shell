# Roadmap & Session Playbook — `mako-shell`

Living guide for continuing the extraction of legacy Mako (`X:\Projects\mako` @ `bd5419d`, read-only reference) into the v2 `mako-shell` architecture. Update this file at the end of every completed block so the next human or AI session can resume in under 30 seconds.

---

## Current State (2026-12-30)

- **Branch / commit:** `main` at `5d25e75` (31 tests passing incl. `architecture_rules`, `clippy -D warnings` and `fmt` clean).
- **What runs now on Windows 11:**
  - Real Dock on D3D11 + DirectComposition + verbatim legacy HLSL (`dock_glass.hlsl`, `glass_blur.hlsl`) with `DwmSharedVisual` → `DxgiFallback` → `WallpaperBlur` fallback tiers.
  - Real high-DPI OS application icons extracted asynchronously on a 0%-idle COM STA worker (`win_icons.rs`).
  - Event-driven open-window tracking (`SetWinEventHook` + `EnumWindows`), running indicator dots, pinned/unpinned separator, click-to-focus/restore/launch (`tracker.rs`, `dock.rs`).
  - macOS cosine-squared magnification with critically damped springs paced by a high-res waitable timer at display refresh rate (verified at 144 Hz) and dropping back to blocking `GetMessageW` (**0% CPU / 0% GPU** at idle).
  - Floating `WDA_NONE` Liquid Glass context menu anchored strictly above the resting pill top (`rest_pill.y`), backed by EN-US / PT-BR i18n (`i18n.rs`, `menu.rs`, `glass_menu.rs`).
  - Auto-hide state machine (`Never` / `Always` / `WhenCovered`), fullscreen suppression, 2-px bottom-edge reveal trigger, and critically damped `DockSlide` spring (`visibility.rs`, `auto_hide.rs`).
  - Multi-monitor Dock orchestration (`Main` / `All` displays) sharing a single GPU device, DirectComposition context, and icon cache across surfaces (`monitors.rs`, `host/`).
  - Live IPC & CLI controls (`mako-ctl`: `status`, `theme`, `hide`, `magnification`, `displays`, `refresh`, `settings open`, `quit`).
- **Known manual gaps not yet verified on physical hardware:** physical mouse hover/right-click inspection of the glass menu, multi-monitor setup with 2+ physical monitors attached, and long-run GPU counter trace after adding the animation loop.

---

## Extraction Order (Next Blocks)

### Block S1 — Dock Complete Parity (current priority)

Finish bringing the Dock to full visual and behavioral parity with legacy Mako before moving to the Menu Bar:

1. **Floating app-name tooltip (`dock_name`):** show the hovered app's name cleanly above the resting pill top (never colliding with magnified icons or open context menus), using the same glass/typography language.
2. **Persistence (`dock.json`):** persist pinned apps, display mode (`main`/`all`), hide mode, magnification toggle, and theme preference under `%APPDATA%\MakoShell\` (read-compatible or isolated v2 path, never corrupting legacy config).
3. **Drag-to-reorder & tear-off unpin:** drag pinned/running icons smoothly with neighbor-parting springs (`offset_x`), drag into pinned section to pin, drag off the Dock to unpin (with legacy `dock_layout.rs` semantics).
4. **Launch bounce & attention badge:** finite launch hop animation until the app's window appears (settling cleanly to 0% idle) and subtle attention indicator.
5. **Trash & Stacks utility section:** second right-hand separator + Trash (with empty/full icon & Empty Trash confirmation) and folder Stacks.
6. **AppBar reservation & Dock position (`Bottom` / `Left` / `Right`):** reserve screen edge when `DockHideMode::Never` (`appbar.rs`) and support vertical orientations.
7. **Continuous live backdrop (without busy-polling):** extract the event-driven shared-visual / window-move backdrop update path from legacy `dwm_capture.rs` / `dock_capture.rs` so non-foreground windows moving behind the Dock stay live while keeping **0% GPU at rest**.

### Block S2 — Menu Bar Extraction

Extract the top Menu Bar sharing the same `Gpu` + `DCompContext` + HLSL glass stack:

- `shell-domain` & `shell-ui`: pure menu bar layout (`menu_bar_layout.rs`), clock/status formatting, app-menu model, and shell-local i18n strings.
- `shell-compositor-win`: `menu_bar_window`, `menu_bar_controller`, `menu_glass_gpu`, system tray/status indicators, and global shortcuts.
- Keep `WDA_NONE`, zero DWM/process injection, and 0% GPU at idle.

### Block S3 — `mako-ipc` Promotion & Settings v2

- Promote the protocol layer from `crates/shell-ipc` into `mako-sdk/crates/mako-ipc` (pure NDJSON protocol, no OS calls).
- Replace the legacy `mako-settings.exe` launch hook with the new `mako-sdk`-based Settings app wired live to `mako-shell` over `mako-ipc` (theme, quality tier, Dock hide/magnification/displays/position).
- Update `mako-shell`'s `Cargo.toml` pin to the released `mako-sdk` tag (`v0.3.0+`).

### Block S4 — Remaining Shell Surfaces & Cutover (B6)

- Extract Desktop (`desktop-ui` + `desktop`), Finder (`finder-core`/`finder-ui`), and window animations (`win_anim`).
- Only after parity + rollback rehearsal are signed off, execute B6 cutover (including `mako-calculator` per `mako-calculator/docs/cutover.md`).

---

## Session Playbook (How to Work in This Repo)

Follow this checklist in every session (human or AI):

1. **Boundaries are non-negotiable:**
   - Never modify `X:\Projects\mako` (read-only reference at `bd5419d`).
   - Keep `shell-domain`, `shell-ui`, and `shell-ipc` strictly pure (`#![forbid(unsafe_code)]`, zero Win32/DComp/GPU deps).
   - Confine all OS/GPU FFI to `shell-compositor-win` with explicit `// SAFETY:` comments.
   - Keep every `.rs` file **`<= 500` lines** (enforced automatically by `crates/shell-domain/tests/architecture_rules.rs`).
   - Put all user-facing strings in `crates/shell-domain/src/i18n.rs` (EN-US + PT-BR); zero hardcoded UI text.
2. **TDD first for pure logic:**
   - Write a failing test in `shell-domain/tests/` or `shell-ui/tests/` before implementing new domain/layout/physics rules.
3. **Preserve provenance & idle guarantees:**
   - Record legacy source paths and commit (`bd5419d`) in module doc headers and [extraction-map.md](extraction-map.md).
   - Never introduce polling timers or continuous frame loops at rest; animations must settle to `GetMessageW` (`idle: true`, unchanged `present_count`).
   - Keep `WDA_NONE` at rest and preserve the `DwmSharedVisual` → `DxgiFallback` → `WallpaperBlur` fallback order.
4. **Verify before committing:**
   ```powershell
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cargo build --release -p shell-bin -p shell-ctl
   ```
   Run a quick live smoke check of `target\release\mako-shell.exe` + `mako-ctl.exe status` / `quit` whenever `shell-compositor-win` changes, and confirm `idle=true` with stable `present_count`.
5. **Commit cleanly (SRP) & update handoff:**
   - Split commits by single responsibility (`domain`, `ui`, `ipc`, `compositor-win`, `docs`), ensuring every commit compiles cleanly on its own.
   - Update **Current State** above and [extraction-map.md](extraction-map.md) before closing the session.
