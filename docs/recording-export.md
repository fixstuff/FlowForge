---
id: recording-export
title: Recording, Playback & Standalone Export
sidebar_position: 7
---

# Saving Music, Playback & Standalone Binary Export

## Live Stereo Audio Recording & Playback

Use the top-bar transport strip in Studio (or REST/MCP endpoints) to capture and audition your synth live:

- **Rec:** Captures live stereo synth output at full native sample rate (up to 5 minutes).
- **Stop:** Ends recording or playback.
- **Play:** Plays back the recorded or loaded `.wav` file through the live audio engine.
- **Save WAV:** Exports standard 16-bit PCM stereo `.wav` (zero external codecs required).
- **Load WAV:** Loads any 16-bit mono/stereo `.wav` file (with automatic sample-rate resampling) for instant playback.
- **Fast Offline Bounce (`POST /api/record/bounce`):** Renders exact N seconds of your sequencer + poly synth + FX directly to `.wav` faster than real time.

## Export Standalone Binary (Minus Docs)

Choose **File -> Export Standalone App...** (or click **Export App** in the toolbar) to bundle your schematic into a single self-contained native executable based on `ff-runner`.

- **Zero Docs Overhead:** The embedded Docusaurus-style docs portal is linked exclusively into `ff-studio` — exported binaries contain zero HTML/Markdown documentation.
- **Optional ControlForge API Addon Mode:** Launch any exported binary with `FF_API_PORT=7420` (or `--api-port 7420`) to control it live from ControlForge ST code or external MIDI routers.
