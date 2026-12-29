# Idle measurement method and raw results

**Validated build:** `mako-shell` code at `6a8f0bcf5ae18ba90379555daa85cf738d60f219`
(`feat: run extracted Dock slice with live glass, fallback and IPC`).

**Host:** Windows 11 Home Single Language `10.0.26200` (build 26200); 16 logical processors;
primary display 1920×1080 at 96 DPI; Dock adapter `AMD Radeon(TM) Graphics` (driver
31.0.21925.1001). A Parsec virtual display adapter is also present.

**Surface measured:** `mako-shell.exe` PID 14328, tier `DwmSharedVisual`, theme dark,
346×165 canvas, 242×61 glass pill, `WDA_NONE`.

## Procedure

1. Built the binaries with `cargo build -p shell-bin -p shell-ctl`.
2. Started `mako-shell.exe --theme dark --settings-exe ...` hidden from the terminal, waited for
   `mako-ctl status` to report `ready: true`, then let the Dock settle for 5 seconds.
3. Ran `scripts/measure-idle.ps1 -ShellPid 14328 -DurationSeconds 30 -ParkPointer`:
   - it moves the pointer to (30, 30) before sampling and restores its previous position after;
   - it reads GPU Engine counters for 30 one-second samples;
   - it reads `TotalProcessorTime`, `WorkingSet64` and `PrivateMemorySize64` from the process
     before and after the sample window;
   - it calls `mako-ctl status` once before and once after, without any render-triggering
     command. `mako-ctl status` is a read-only IPC reply and does not wake or redraw the UI.
4. Raw data was kept in this directory; the log from the run is `shell-idle.log`.

GPU counter command:

```powershell
Get-Counter -Counter '\GPU Engine(*)\Utilization Percentage' -SampleInterval 1 -MaxSamples 30
```

For each sample, all `pid_14328_*` engine instances were summed. The 30 samples produced 300
per-process instance rows. The all-engine sum is also saved for context; it is **not** a
normalized overall GPU percentage and is not used for the 0% claim.

## Measured result

| Metric | Result |
| --- | ---: |
| Sample window | 31.381 s |
| GPU Engine samples | 30 |
| Dock process engine-instance rows | 300 |
| Dock GPU average | **0.0%** |
| Dock GPU maximum | **0.0%** |
| CPU time in window | **0 s** (4-decimal resolution) |
| CPU as % of 16 logical CPUs | **0.0%** |
| Working set before / after | 32,595,968 / 32,546,816 bytes (≈31.1 / 31.0 MiB) |
| Private bytes before / after | 21,696,512 / 21,696,512 bytes (≈20.7 MiB) |
| Threads / handles after | 16 / 293 |
| `present_count` before → after | 1 → 1 (**Δ 0**) |
| `capture_count` before → after | 1 → 1 (**Δ 0**) |
| Status `idle` / `wda` after | `true` / `WDA_NONE` |
| Pointer | parked away during sampling; `-ParkPointer` recorded and restored it |

The all-engine sum averaged 95.0493% in this window (mostly other processes on the shared GPU);
that number is context only. The Dock's own GPU engine instances remained exactly zero.

Raw files:

- `idle-summary.json` — complete host/process/measurement record.
- `gpu-engine-samples.csv` — 300 Dock-process rows (invariant decimal values).
- `gpu-system-summary.csv` — 30 rows of all-engine sums.
- `shell-idle.log` — Dock log up through the idle sample.

## Positive control: the counter does see this Dock

To show that 0.0% is not a dead counter, the same process (PID 14328) was sampled for 12
seconds while 180 hover `WM_MOUSEMOVE` messages were posted to the Dock window, forcing 270
additional frames. The pointer itself was not moved.

| Metric | Result |
| --- | ---: |
| GPU samples | 12 |
| Dock-process instance rows | 120 |
| Samples with Dock GPU > 0 | 9 of 12 |
| Maximum Dock GPU percentage | 0.4170568% |
| Nonzero rows | 9 |
| `present_count` before → after | 2 → 272 (**Δ 270**) |

Thus the per-process GPU counter reports the Dock while it is rendering and reports 0.0% after
it settles. See `gpu-active-control.json` and `gpu-active-control.csv`.

## Caveats

- This is one Windows 11 host, one 1920×1080 96-DPI monitor, one hardware adapter.
- The GPU Engine counter has finite resolution; "0.0%" means every sampled counter value was
  exactly zero, not a claim below the counter's resolution.
- The measurement does not claim system-wide GPU idle: other processes were using the GPU.
- Screenshots were taken only of the Dock's own 346×165 window rectangle; CUA app approval was
  unavailable in this delegated run, so physical pointer clicking is a manual/unverified item.
  Pointer parking and restoration were done with the documented Win32 cursor calls in the
  measurement script.
