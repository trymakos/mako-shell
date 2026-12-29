# Mako Shell

New home of the Mako v2 shell: Dock, menu bar, glass menus, desktop host, window animations, Settings, Finder and control/recovery.

License: **GNU General Public License v3.0** (`GPL-3.0-only`). See [LICENSE](LICENSE).

## Status

**B5 Dock vertical slice is running (2026-12-29).** `mako-shell.exe` from this repository
shows a real Dock glass surface on Windows 11:

- **Live glass:** four-icon Dock pill drawn by DirectComposition + D3D11 using the legacy
  `dock_glass.hlsl` verbatim and the extracted wide-blur pass.
- **Real capture and fallback:** `DwmSharedVisual` (Windows.Graphics.Capture) →
  `DxgiFallback` (desktop duplication) → `WallpaperBlur` (current wallpaper, decoded and
  resized). The selected tier is probed, logged and returned by `mako-ctl status`.
- **Live IPC theme:** `mako-ctl theme light|dark|system` updates the running Dock (same PID,
  new frame, no restart); the foreground-change hook also recaptures the backdrop without a
  timer or frame loop.
- **Settings launch:** the Settings icon or `mako-ctl settings open` launches a sibling
  `mako-settings.exe` (or `--settings-exe PATH` / `MAKO_SETTINGS_EXE`).
- **Idle:** measured at **0.0% GPU**, **0.0 CPU seconds** over 30 s, present/capture counters
  unchanged, `WDA_NONE`; see [the B5 status](docs/b5-status.md#idle-measurement).

Not yet in this repository: the full Dock feature set (magnification, running indicators,
real app icons, open-app tracking, menus, auto-hide), a new Settings app (the launch hook
currently starts the legacy binary), the menu bar, Finder, and the continuous legacy DWM
capture worker. See [the extraction map](docs/extraction-map.md) and
[the remaining gaps](docs/b5-status.md#remaining-gaps--not-verified).

## Architecture

| Crate | Role |
| --- | --- |
| `shell-domain` | Pure theme preference, Dock actions and backdrop-tier policy (`mako-core` contracts) |
| `shell-ui` | Pure layout using pinned `mako-theme` Dock tokens, hit testing and CPU icon art |
| `shell-ipc` | Pure NDJSON control protocol and status types |
| `shell-compositor-win` | All Win32, DComp, D3D11, HLSL, capture, input and host FFI |
| `shell-bin` | `mako-shell.exe`: CLI, Dock host and named-pipe control server |
| `shell-ctl` | `mako-ctl.exe`: NDJSON client |

The SDK is pinned at `a873865b13ebe43b0ebe3fdb54f9914e0458709a` ([mako-sdk](https://github.com/trymakos/mako-sdk)).
The legacy monorepo was read at `bd5419d5b501c191bdecd2a125db905db2422ec6`; it is reference-only and was not modified.

## Run

```powershell
cargo build -p shell-bin -p shell-ctl
.\target\debug\mako-shell.exe --theme dark
.\target\debug\mako-ctl.exe status
.\target\debug\mako-ctl.exe theme light
.\target\debug\mako-ctl.exe refresh
.\target\debug\mako-ctl.exe settings open
.\target\debug\mako-ctl.exe quit
```

`--tier auto|dwm|dxgi|wallpaper` selects the capture tier for diagnosis. `--settings-exe PATH`
points at a Settings binary; otherwise `MAKO_SETTINGS_EXE` or a sibling `mako-settings.exe`
is used. The control pipe is `\\.\pipe\mako-shell-b5-<user>`.

## Evidence and checks

- [B5 close-out report](docs/b5-status.md)
- [Extraction map and provenance](docs/extraction-map.md)
- [Idle measurement method and results](docs/evidence/idle/README.md)
- Screenshots: [dark dock](docs/evidence/screenshots/dock-dark.png),
  [light dock after live IPC](docs/evidence/screenshots/dock-light.png),
  [re-captured cyan](docs/evidence/screenshots/recapture-cyan.png),
  [re-captured orange](docs/evidence/screenshots/recapture-orange.png)

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

## Working rules

See [AGENTS.md](AGENTS.md). The legacy monorepo is **reference/read-only**; production Mako
and the calculator cutover (B6) are untouched.
