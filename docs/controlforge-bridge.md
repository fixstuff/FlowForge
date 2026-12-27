---
id: controlforge-bridge
title: ControlForge Bidirectional Bridge
sidebar_position: 6
---

# ControlForge Bidirectional Audio, MIDI & Hardware Bridge

Run either Studio or a **zero-docs exported standalone binary** alongside ControlForge to turn your synth into a live hardware-synchronized audio & show-control addon.

## Sub-Millisecond Real-Time Sync (Shared Memory + Raw MIDI UDP)

For zero-jitter hardware MIDI (e.g. USB Pico 2 -> ControlForge `stvm`/`rtbc` -> Synth) and 100+ Hz audio-reactive DMX/servos, use the audio-thread fast path directly (zero HTTP overhead):

1. **POSIX Shared Memory (`mmap`, `< 5 µs`):**
   - Mapped automatically at `/dev/shm/flowforge_rt` (1,272 bytes; inspect live path & offsets via `GET /api/rt_sync`).
   - **Synth -> ControlForge (offset 24..240):** `peak_l`, `peak_r`, `bass`, `mid`, `high`, `sequencer_step`, `spectrum[48]` updated directly from the real-time audio callback with atomic sequence counter `telemetry_seq` (offset 12).
   - **ControlForge -> Synth (offset 240..1272):** Lock-free 256-slot SPSC MIDI ring (`cmd_write_idx`, `cmd_read_idx`, `cmd_ring[256][4]`). Write `[status, d1, d2, 0]` and increment `cmd_write_idx` — drained straight on the real-time audio thread!
2. **Raw 3-Byte MIDI UDP (`< 0.1 ms`, default UDP `7426` Studio / `7427` Standalone):**
   - Blast standard MIDI 1.0 wire bytes (`0x90 note vel`, `0x80 note 0`, `0xB0 cc val`, `0xFA`/`0xFC`) or compact JSON (`{"op":"note_on","note":60}`, `{"op":"sub_telemetry","port":7428}`).

## ControlForge -> Synth (MIDI, CC & Sequencer over REST)

Call from ControlForge ST code, Node-RED, or scripts against `http://127.0.0.1:7420`:

- **Polyphonic Note On / Off:**
  - `POST /api/midi/note_on` -> `{ "note": "C4" }` or `{ "note": 60 }`
  - `POST /api/midi/note_off` -> `{ "note": "C4" }`
  - `POST /api/midi/panic` -> `{ "stop_sequencer": true }`
- **Real-Time MIDI CC & Parameter Modulation:**
  - `POST /api/midi/cc` -> `{ "cc": 74, "value": 108 }` (74=Cutoff, 71=Resonance, 73=Attack, 72=Release, 91=Reverb, 93=Chorus, 94=Drive, 7=Gain)
  - Or target any knob by name: `{ "target": "Cutoff", "value": 0.8, "normalized": true }`
- **External PLC/ST Step Clock:**
  - `POST /api/sequencer/step` -> `{ "step": 4, "trigger": true }` drives the 16-step sequencer directly from an ST timer or encoder!
- **Instant Preset Switching:**
  - `POST /api/presets/select` -> `{ "name": "Blade Brass" }`

## Synth -> ControlForge (DMX Lighting, LEDs, Servos)

1. **Pull via REST (`GET /api/audio`):** Returns `peak_l`, `peak_r`, `bands: { bass, mid, high }`, full 48-bin `spectrum`, `sequencer_step`, `held_notes`, and `active_voices` — map `bands.bass` to DMX dimmer/strobe, `bands.mid` to RGB LED strip, and `sequencer_step` to servo positions!
2. **Push via `ControlForgeTag` Node:** Drop a `ControlForgeTag` component directly onto the schematic to read/write live ControlForge PLC tags every scan.

## Running an Exported Binary as a Headless/Panel Addon

Exported standalone binaries omit all documentation for minimal size, and automatically expose the live ControlForge MIDI/Audio API whenever launched with `FF_API_PORT=7420` (or `--api-port 7420`).
