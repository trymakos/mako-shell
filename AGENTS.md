# AGENTS.md — mako-shell

Concise, non-negotiable rules for the new Mako shell workspace.

## Boundaries

1. **Legacy monorepo is reference-only.** `X:\Projects\mako` (and its GitHub copy) stays untouched while the new shell is extracted. Copy proven modules deliberately; never point a manifest at the legacy repository as a dependency.
2. **B6 is out of scope.** Do not cut over the calculator, replace production Mako, or remove legacy apps until a separate cutover block is approved.
3. **New boundaries are the point.** `shell-domain`, `shell-ports` and `shell-ui` are pure Rust with no Win32/DComp/capture/HLSL or GPU dependencies. All OS/window/compositor FFI stays in `shell-compositor-win` (or a similarly named OS crate) behind explicit `// SAFETY:` justifications.
4. **Reuse the proven pipeline.** Extract DWM capture, DirectComposition, glass shaders and device-loss handling from the legacy `platform-windows` code instead of building a generic GPU renderer from scratch.
5. **Every extracted module records its origin.** Note the source path/commit for code copied from the legacy monorepo; keep the GPL-3.0-only license intact.

## Limits

- Max **500 lines per `.rs` file**; split by responsibility before hitting the cap.
- `#![forbid(unsafe_code)]` in pure crates. FFI only in the isolated compositor crate.
- No hardcoded user-facing text: shell strings must go through a shell-local i18n catalog once UI text exists.
- **Idle budget:** animations settle; at rest the shell issues no frame requests. Target **0% GPU at idle** and no polling loops.
- **Fallback is a first-class path:** `DwmSharedVisual` → `DxgiFallback` → `WallpaperBlur`; a failed capture/device path must degrade, never crash or busy-loop.
- Privacy and constraints carried over from legacy Mako: no DWM injection, no external-process injection, capture stays within the shell's own compositing path, menus stay `WDA_NONE` where applicable.

## Workflow

1. Write or identify a failing test before implementing pure logic. GPU/host paths need a measurement or a runnable smoke check recorded in docs.
2. Keep the first slice vertical: one real surface (Dock first) with live glass, fallback, IPC theme broadcast, Settings launch and idle measurement.
3. Before claiming completion run the relevant checks and record exact commands/results. Manual GPU idle/IME/UIA checks that could not be performed must be stated as not performed.
4. Do not put scratch files or secrets in the repository.
