# B5 close-out — Dock vertical slice

**Date:** 2026-12-29  
**Validated code commit:** `6a8f0bcf5ae18ba90379555daa85cf738d60f219`  
**Earlier milestone:** `4f487b0` (pure domain/UI/IPC foundation)  
**Legacy reference:** `X:\Projects\mako` at `bd5419d` — read-only and unmodified  
**SDK pin:** `a873865b13ebe43b0ebe3fdb54f9914e0458709a`

## Verdict

**B5 can honestly be called closed for the first Dock vertical slice, with the two scope
caveats recorded below:** (1) Settings launch starts the existing legacy `mako-settings.exe`;
no new Settings app was extracted, and (2) live backdrop updates are triggered by startup,
explicit `refresh`, and foreground-window changes, not by a continuous legacy DWM shared-visual
worker, so arbitrary non-foreground window motion/content is not tracked automatically.

If either of those is required as a hard closure condition (new-architecture Settings, or
continuously live tracking of all desktop content behind the Dock), B5 remains open on that
specific item. Everything else in the seven closure criteria is delivered and evidenced below.

## What runs now

`mako-shell.exe` built from this repository shows a real Dock on Windows 11:

- four symbolic icons (Files, Settings, Terminal, Notes) in one glass pill;
- the pill is rendered through DirectComposition + D3D11 with the legacy Dock glass shader
  verbatim (`dock_glass.hlsl`, SHA-256 `1D52F8…3B8774`) and the extracted wide blur;
- real desktop capture, a three-tier fallback, live theme IPC, a foreground-event recapture
  hook, Settings launch, and an event-driven message loop with no timer/frame loop at rest.

Code commit: `6a8f0bc`. `mako-ctl` is built from the same workspace.

## Seven closure criteria

| # | Criterion | Status | Evidence |
| ---: | --- | --- | --- |
| 1 | One real shell surface running from the new architecture on Windows 11 | **Met** | `mako-shell.exe` built from `shell-bin` + `shell-compositor-win`; 346×165 canvas / 242×61 glass pill at 1920×1080, PID 14328; screenshots [dark](evidence/screenshots/dock-dark.png) and [light](evidence/screenshots/dock-light.png); status in `evidence/idle/idle-summary.json`. |
| 2 | Live glass using proven DWM capture + DComp/D3D11 + HLSL; extract, do not rewrite a generic renderer | **Met for the slice, with caveat** | `dock_glass.hlsl` and `glass_blur.hlsl` are byte-identical legacy copies; DComp/GPU/blur/draw code extracted/adapted from legacy; real Windows.Graphics.Capture monitor frame blurred by the legacy shader; recapture on explicit `refresh` and on foreground change. Caveat: compact new WGC/DXGI host replaces the huge legacy worker; no automatic tracking of non-foreground content. See [extraction map](extraction-map.md). |
| 3 | Real `DwmSharedVisual → DxgiFallback → WallpaperBlur` fallback, probed and logged | **Met** | Auto selected `DwmSharedVisual` (WGC 1920×1080, border disabled, cursor excluded). Forced final-build runs: `DxgiFallback` PID 14956 (`DXGI desktop duplication 1920×1080`), `WallpaperBlur` PID 6488 (decoded wallpaper `(2012,1132) → 1920×1080`). Status/logs in `evidence/tiers/`. Selection uses `shell_domain::choose_tier` over SDK `Capabilities`; automatic WGC-failure injection was not exercised end-to-end. |
| 4 | IPC theme update applies live without restart | **Met for the single Dock surface** | `mako-ctl theme light` on PID 14328: same PID, `theme dark → light`, `present_count 1 → 2`, `theme_generation 0 → 1`; log shows the theme frame presented before the acknowledgement; [light screenshot](evidence/screenshots/dock-light.png). This is a direct command/ack on the control pipe, not a multi-subscriber pub/sub broadcast. |
| 5 | Settings launch from the shell if feasible; record why if not | **Met as a launch hook; legacy app caveat** | Settings icon and `mako-ctl settings open` share the launch path. On the final build `mako-ctl settings open` launched `X:\Projects\mako\target\release\mako-settings.exe` (PID 1300, window title “Mako Settings”); the foreground event then recaptured the Dock (`capture_count 1 → 2`, `present_count 272 → 273`). No Settings source is in this repo; the launched app is legacy and not wired to the new pipe. Sibling discovery exists; the verification used explicit `--settings-exe`. |
| 6 | 0% GPU at idle measured after settle, plus CPU and memory; no busy loop/continuous frames | **Met** | 30 s window on PID 14328: **GPU 0.0% avg and max** (300 Dock engine rows), **0.0 s CPU**, WorkingSet 32.55 MB (31.1 MiB), `present_count` and `capture_count` both 1 → 1, `idle: true`, `WDA_NONE`. Positive control while forcing 270 frames: 9/12 GPU samples nonzero, max 0.4171%. Details and raw files: [idle README](evidence/idle/README.md). |
| 7 | Extraction map/status updated with what moved, provenance and remaining work | **Met** | [Extraction map](extraction-map.md) and this close-out; raw progress/evidence logs under `docs/evidence/`. |

## Host and surface

- Windows 11 Home Single Language `10.0.26200` (build 26200), 16 logical processors.
- Primary display 1920×1080 at 96 DPI; adapter `AMD Radeon(TM) Graphics` (driver
  31.0.21925.1001); a Parsec virtual display adapter is also enumerated.
- Dock window: 346×165 px canvas at (787, 911); glass pill 242×61 px; 52 DIP shadow/lens
  margin around the pill; four 56 DIP icon cells.
- Window ex-style: `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE |
  WS_EX_NOREDIRECTIONBITMAP`; hit-testing returns `HTTRANSPARENT` outside the pill.
- Adapter GL/API: **D3D11 + DirectComposition + HLSL** (not OpenGL). The status reports
  `renderer: "D3D11 + DirectComposition + HLSL"`.

## Live capture and recapture

**Startup:** auto tier uses `DwmSharedVisual` through `Windows.Graphics.Capture` with a
free-threaded frame pool, monitor item, `SetIsBorderRequired(false)` and cursor capture off.
The frame is copied into an owned SRV texture before the Dock is shown. Log:
`capture: success DwmSharedVisual: WGC monitor 1920x1080, border disabled, cursor excluded`.

**Explicit refresh:** `mako-ctl refresh` recaptures and redraws. To avoid feeding the Dock's own
pixels into its glass, the window is temporarily `WDA_EXCLUDEFROMCAPTURE` for the capture and
immediately restored to `WDA_NONE`; the log records `WDA_EXCLUDEFROMCAPTURE for capture,
restored WDA_NONE`. On the pre-hook validation build, `refresh` moved `capture_count 1 → 2`
and `present_count 1 → 2`, while `wda` reported `WDA_NONE`; the recapture screenshots
[cyan](evidence/screenshots/recapture-cyan.png) and
[orange](evidence/screenshots/recapture-orange.png) show the glass changing after refresh over
a controlled test window.

**Event-driven:** a `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` posts one private window
message; the UI thread recaptures once and returns to the message loop. No timer or polling loop
is involved. Verified on the final build: launching Settings caused a foreground event at
~88.7 s, `capture_count 1 → 2`, `present_count 272 → 273`, and restored `WDA_NONE`.

**Not automatic:** a non-foreground window moving or changing its content behind the Dock does
not trigger a recapture. That would need the legacy DWM shared-visual notification/worker or a
broader event policy.

## IPC and Settings evidence

Final-build theme test, same PID 14328:

```text
before: theme=dark present=1 gen=0
after:  theme=light dark=false present=2 gen=1
[52996ms] ipc: theme.set mode=light applied live; frame presented
```

`mako-ctl theme` returned the new status only after the frame was presented. The dock was not
restarted. The IPC protocol is NDJSON over `\\.\pipe\mako-shell-b5-Daniel` for this user.

Settings final-build test:

```text
settings_response_ok=True message=launched Settings: X:\Projects\mako\target\release\mako-settings.exe (pid 1300)
window title: Mako Settings
[88734ms] event: foreground changed; recapturing backdrop
[88819ms] recapture: tier=DwmSharedVisual capture_count=2
[88819ms] render: present=273 reason=recapture
```

Earlier on the same launch path, a Settings-icon click was exercised by posting
`WM_LBUTTONDOWN`/`WM_LBUTTONUP` to the Dock's own window at the Settings icon's canvas
coordinate; it launched legacy Settings PID 16824 and appeared in the log as
`action: settings -> launched Settings...`. This tests the WndProc hit-test/action path without
moving the user's pointer; a physical system-mouse click is a manual item (see “Not verified”).

## Idle measurement

Final run, pointer parked away, 5 s settle after `ready`, 30 one-second GPU samples:

| Metric | Value |
| --- | ---: |
| Dock GPU average / max | **0.0% / 0.0%** (30 samples, 300 per-process rows) |
| CPU time / percent of 16 logical CPUs | **0 s / 0.0%** (31.381 s window) |
| Working set before / after | 32,595,968 / 32,546,816 bytes (≈31.1 / 31.0 MiB) |
| Private bytes before / after | 21,696,512 / 21,696,512 bytes (≈20.7 MiB) |
| Threads / handles after | 16 / 293 |
| `present_count` / `capture_count` | 1 → 1 / 1 → 1 |
| `idle` / `wda` | `true` / `WDA_NONE` |

Positive control on the same PID: 180 posted hover messages caused 270 frames; 9 of 12 GPU
samples and 9 of 120 per-process rows were nonzero, max **0.4171%**. The counter therefore
does observe this Dock when it renders. Full method, raw CSV/JSON and caveats are in
[evidence/idle/README.md](evidence/idle/README.md).

## How to reproduce

```powershell
cd X:\Projects\mako-shell
cargo build -p shell-bin -p shell-ctl

.\target\debug\mako-shell.exe --theme dark
# optional Settings target:
#   --settings-exe X:\Projects\mako\target\release\mako-settings.exe

.\target\debug\mako-ctl.exe status
.\target\debug\mako-ctl.exe theme light     # live, same PID
.\target\debug\mako-ctl.exe refresh         # recapture + redraw
.\target\debug\mako-ctl.exe settings open
.\target\debug\mako-ctl.exe quit
```

For an idle measurement, park the pointer away from the Dock, wait at least 5 s after `ready`,
leave the Dock idle, then run:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\measure-idle.ps1 `
  -ShellPid <mako-shell pid> -DurationSeconds 30 -OutDir .\docs\evidence\idle -ParkPointer
```

For tier diagnosis, launch with `--tier dwm`, `--tier dxgi` or `--tier wallpaper`; auto logs
each attempted tier and falls through on failure. Final-build tier captures are in
`evidence/tiers/`: `dxgi-status.json`, `dxgi.log`, `wallpaper-status.json`, `wallpaper.log`.

## Checks run

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

- **20 tests passed, 0 failed** (`shell-domain` 6, `shell-ipc` 5, `shell-ui` 9).
- Clippy clean with `-D warnings`.
- Every `.rs` file is under the 500-line cap.
- No `cargo fmt --all` was run; only the six touched packages were formatted.

## Remaining gaps / not verified

- **Dock product features:** only four symbolic launchers; no magnification, running indicators,
  real app icons from the OS, open-app tracking, launch bounce, right-click glass menu,
  auto-hide, appbar/reserved area, multi-display Dock set, drag-to-reorder, or i18n text.
- **Settings:** launch hook verified against the legacy app; no new Settings crate/surface, no
  Settings→Dock live theme integration, and sibling auto-discovery was not independently
  exercised (verification passed an explicit `--settings-exe`).
- **Live desktop tracking:** foreground-change recapture and explicit refresh work; arbitrary
  non-foreground content movement is not tracked. Legacy DWM private shared-visual worker not
  extracted.
- **Capture internals:** `DwmSharedVisual` uses Windows.Graphics.Capture, not the legacy
  DWM-private shared visual; the compact WGC/DXGI loops are new code with real-run evidence,
  not copied legacy workers. Automatic failure injection (WGC fail → DXGI → wallpaper) was not
  run end-to-end; each tier was validated by forcing it, and the tier-selection policy has
  unit tests.
- **Manual/unverified:** physical system-pointer clicks on the Dock (the icon click path was
  verified with posted window messages), 125%/150%/200% physical DPI and multi-monitor
  placement (layout only unit-tested at 150%), long-run/24 h stability, GPU device-loss
  recovery, UIA accessibility, IME, and wallpapers wider/taller than the monitor in unusual
  aspect ratios.
- **Constraints:** WDA_NONE at rest and in status; a transient `WDA_EXCLUDEFROMCAPTURE` is used
  only during recapture. If “Dock stays WDA_NONE” is interpreted as absolutely no transient
  exclusion, that is a deviation to review.
- **No CUA verification:** CUA app approval was unavailable in this delegated run
  (`APP_APPROVAL_UNAVAILABLE`); screenshots were captured only of the Dock's own window
  rectangle via `CopyFromScreen`, not the whole desktop. The pointer was parked for measurement
  and restored to its saved position after testing.

## B5 answer

**Yes for the seven criteria as scoped to this first Dock vertical slice, with the two
recorded caveats (legacy Settings behind the launch hook; live recapture limited to
startup/explicit refresh/foreground changes).** The full legacy capture worker, the new
Settings surface, and the complete Dock feature set remain future extraction work.
