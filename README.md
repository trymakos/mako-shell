# Mako Shell

New home of the Mako v2 shell: Dock, menu bar, glass menus, desktop host, window animations, Settings, Finder and control/recovery.

License: **GNU General Public License v3.0** (`GPL-3.0-only`). See [LICENSE](LICENSE).

## Status

Bootstrap (2026-12-29). This repository was created empty and the first extraction is starting. **No shell surface runs from this repository yet.** Production Mako still lives in the legacy `trymakos/mako` monorepo until the calculator/app cutovers are approved; B6 is explicitly out of scope for this phase.

The first vertical slice is the **Dock** on Windows: extract the proven capture/DirectComposition/glass stack into a new compositor crate, add a real capability fallback, broadcast a theme change over IPC, open Settings, and measure idle cost (target: 0% GPU when settled).

## Architecture

- [Shell spike (B5) — contracts and extraction map](https://github.com/trymakos/mako-sdk/blob/main/docs/shell-spike.md)
- [Host gate (B3) — accessibility, input, resize and dialog prerequisites](https://github.com/trymakos/mako-sdk/blob/main/docs/host-gate.md)
- SDK: [`trymakos/mako-sdk`](https://github.com/trymakos/mako-sdk)

## Planned workspace (candidates)

| Crate | Role |
| --- | --- |
| `shell-domain` | Pure shell models, preferences and appearance/theme domain |
| `shell-ports` | Boundaries between domain, UI and OS/compositor |
| `shell-ui` | Shell layout and drawing models |
| `shell-compositor-win` | Windows host: DWM capture, DirectComposition, HLSL glass, fallback and device-loss handling |
| `shell-bin` | Executable/bootstrap |

The extraction map, module provenance and honest status live in the B5 report linked above until this repository grows its own design notes.

## Working rules

See [AGENTS.md](AGENTS.md). The legacy monorepo is **reference/read-only** during extraction; do not modify it from this repository's work.
