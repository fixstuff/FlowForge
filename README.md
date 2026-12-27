# FlowForge

[![License: Non-Commercial](https://img.shields.io/badge/License-Non--Commercial-orange.svg)](LICENSE)

A source-available (non-commercial), clean-room, 64-bit native visual dataflow, real-time polyphonic audio/DSP, Lua 5.4 scripting, and interactive Front-Panel studio written in Rust — targeting **Linux, Windows, and macOS**.

![FlowForge Live Synth Workstation Schematic](docs/screenshots/01_flowforge_schematic_workstation.png)

## Showcase

### Interactive Front Panel (64-Step 4-Bar Sequencer, Live Oscilloscope & 512-pt FFT)
![FlowForge Synth Workstation Front Panel](docs/screenshots/02_flowforge_front_panel.png)

### Exported Standalone Native Executables (Zero Docs, ~14–16 MB Release)
Export any schematic into a single self-contained native binary (`ff-runner`) with live audio, optional `--headless` microservice mode, and built-in REST/MCP + sub-millisecond UDP/SHM sync:

| Standalone Synth Workstation Export | Standalone Inclinometer Bench Export (Lua 5.4 Vector Dial) |
| :---: | :---: |
| ![Exported Standalone Synth Workstation](docs/screenshots/06_standalone_synth_workstation_export.png) | ![Exported Standalone Inclinometer App](docs/screenshots/03_standalone_inclinometer_export.png) |

### Exported CLAP (`.clap`) & VST3 (`.vst3`) DAW Plugins (~2.3 MB Release)
Powered by `nih-plug` — drop exported plugins into `~/.clap/` or `~/.vst3/` and play them live in Carla, Qtractor, REAPER, Bitwig, or Ardour with 16 DAW-automatable parameters:

![FlowForge VST3 Running Live Inside Carla](docs/screenshots/05_carla_vst3_plugin_host.png)

### Built-In Docs Portal, Huma-Style OpenAPI 3.1 Explorer & AI MCP Server
Every studio capability is self-describing at `/docs`, `/openapi.json`, `/api/dictionary`, Streamable HTTP `POST /mcp`, and stdio `ff-mcp` (stripped completely from exported binaries and plugins):

![Built-In Documentation, OpenAPI 3.1 & MCP Portal](docs/screenshots/04_docs_api_mcp_portal.png)

---

## Core Features

- **Always-Live Schematic Canvas:** Drop controls, probes, Lua 5.4 cards, 48 kHz DSP Code cards, and polyphonic audio/FX blocks onto the canvas, wire them together, and hear/see signals flow immediately — no separate compile or deploy wait.
- **Multi-Domain Typed Wiring:**
  - **Green (`F`, `I`, `B`, `S`, `T`)** — Deterministic event/control dataflow, wireless Preset Manager, and inline probes
  - **Yellow (`V`)** — Vector graphics streams emitted by inline Lua 5.4 `draw(v)` callbacks into live Display Windows
  - **Red (`M`)** — Live MIDI / PC keyboard, Arpeggiator, 64-Step (4-Bar) Sequencer (`All` 4×16 grid + `B1`–`B4` zoom + `.ffseq.json` Save/Load), and sub-ms external MIDI sync
  - **White (`W`)** — 8-voice polyphonic audio streams (`PolyOsc`, per-voice Cytomic SVF `PolyFilter`, per-voice `PolyAdsr`, `PolyCombiner`)
  - **Blue (`~`)** — Real-time mono audio DSP streams (`AudioDrive` Soft/Tube/Hard/Fold, `AudioChorus`, `AudioDelay`, Schroeder `AudioReverb`, zero-alloc 48 kHz `DspCodeCard` VM, triggered `AudioScope`, 512-pt Hann FFT `AudioSpectrum`, live mic/line `AudioIn`, stereo `AudioOut`)
- **16 Factory Patches (Sound + 4-Bar Groove):** One-click top-bar **Factory Patches** menu (`Acid Starter`, `Super Saw Pad`, `Classic 303 Squelch`, `Dark Berlin Techno`, `Synthwave Pluck Arp`, `West-Coast Fold`, and more) recalling both synth timbre and a matching 64-step progression & BPM.
- **Live Stereo WAV Recorder & Player:** Pure-Rust 16-bit stereo RIFF/WAVE record, playback, save/load (auto-resampling), and fast offline bounce (`POST /api/record/bounce`).
- **One-Click Exports (Zero Docs Overhead):**
  - **Standalone Executable:** Self-contained native binary (`ff-runner` trailer bundle, GUI or `--headless` microservice mode).
  - **CLAP 1.2 & VST3 Plugins:** Unified `nih-plug` `cdylib` (`ff-plugin`) bundling your schematic directly inside `.clap` and `.vst3`.
- **Sub-Millisecond Real-Time Sync (`rt_sync`):** Lock-free POSIX shared memory (`/dev/shm/flowforge_rt`, ~10–17 µs MIDI ring write + live 48-bin FFT/bass/mid/high readback) and raw 3-byte MIDI UDP (`:7426`), verified live with ControlForge and MakerPLC Pico 2 (`examples/controlforge/`).

## Workspace Layout

- `crates/engine` (`ff-engine`) — Graph model, deterministic evaluator, vendored Lua 5.4 runtime, zero-alloc 48 kHz DSP Code VM, `cpal` real-time DSP + WAV recorder, REST/OpenAPI 3.1/MCP engine, `rt_sync` SHM+UDP bus, and standalone/CLAP/VST3 bundlers.
- `crates/studio` (`ff-studio`) — Native `eframe`/`egui` schematic studio, live minimap hierarchy strip, dual-axis toolbox, Front Panel editor, shared widget renderer, and Studio-only embedded Docs Portal.
- `crates/runner` (`ff-runner`) — Zero-docs standalone player binary (GUI Front Panel + optional `--headless` API/MIDI microservice).
- `crates/plugin` (`ff-plugin`) — Zero-docs unified `nih-plug` CLAP + VST3 DAW instrument plugin template.
- `crates/mcp` (`ff-mcp`) — Zero-dependency stdio MCP (JSON-RPC 2.0) bridge binary for AI clients.
- `docs/` — Docusaurus-ready Markdown documentation and sidebar (`docs/docusaurus-sidebar.json`).
- `examples/controlforge/` — Structured Text examples for sub-millisecond ControlForge + MakerPLC Pico 2 MIDI sync.

## Build From Source

```bash
cargo test --workspace
cargo build --release --workspace
./target/release/ff-studio   # or target\release\ff-studio.exe on Windows
```

Keep `ff-studio`, `ff-runner`, and `ff-plugin` in the same folder so **Export Standalone App**, **Export CLAP**, and **Export VST3** locate their templates automatically.

## License

**FlowForge Non-Commercial Source-Available License v1.0** — see [`LICENSE`](LICENSE).

- **Free for personal, educational, and non-commercial use.**
- **Must keep the `FlowForge` name, copyright notice, and `LICENSE` intact** — no rebranding or white-labeling.
- **No commercial use** (no selling, commercial bundling, paid plugins/exports, or commercial redistribution) without a separate written commercial license.
