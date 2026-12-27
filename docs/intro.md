---
id: intro
title: Introduction
sidebar_position: 1
---

# Live Visual Audio & Dataflow Studio

A native 64-bit, always-live visual dataflow studio written in Rust for modular synthesizers, real-time audio DSP, custom Lua 5.4 vector interfaces, hardware/PLC bridges, and standalone executable export.

## Core Architecture

- **Always-Live Schematic Canvas:** Drop components, wire colored pins, and hear/see changes immediately with zero compile-wait cycle.
- **Typed Pin Domains:**
  - **Green (Float / Bool / String / Trigger):** Control-rate signals, knobs, sliders, Lua scripts, and wireless presets.
  - **Blue (Audio Mono):** Real-time 44.1/48 kHz sample-accurate mono audio streams.
  - **White (Poly 8-Voice):** True 8-voice polyphonic stereo-ready audio streams with voice allocation & stealing.
  - **Red (MIDI):** Note events, 16-step sequencer, arpeggiator, and API/ControlForge MIDI control.
  - **Yellow (View):** Vector GUI draw commands (`draw(v)`) from Lua 5.4 directly onto live panels.
- **Built-in Huma-Style REST API + OpenAPI 3.1 + MCP Server:** Every feature in the studio is self-describing and controllable by AI agents or ControlForge ST code over `http://127.0.0.1:7420`.
- **Zero-Docs Standalone Binary Export:** Export any schematic into a single self-contained native executable (`ff-runner` bundle) with the docs portal stripped out, ready to run standalone or as a lightweight ControlForge audio addon.
