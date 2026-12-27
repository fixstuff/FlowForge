---
id: api-mcp
title: REST API, OpenAPI 3.1 & MCP
sidebar_position: 5
---

# Huma-Style REST API, OpenAPI 3.1 & MCP Server

When Studio runs, it starts an embedded zero-dependency HTTP server on `http://127.0.0.1:7420` (override with `FF_API_PORT`).

## Endpoints Overview

- **`GET /docs`** — Interactive built-in Docusaurus-style Documentation Portal & Live API Explorer (Studio only; omitted from exported standalone binaries).
- **`GET /openapi.json`** — Complete self-describing OpenAPI 3.1.0 specification generated from the unified operation registry.
- **`GET /api/dictionary`** — Complete AI Function & Component Dictionary (all blocks, pins, DSP Code functions, Lua API, music scales/helpers).
- **`POST /mcp`** — Streamable HTTP Model Context Protocol (JSON-RPC 2.0) endpoint exposing every studio feature as an MCP tool and resource.
- **`/api/*`** — Typed JSON endpoints for schematic authoring, live synth tweaking, MIDI notes/CC, 16-step sequencer, wireless presets, live WAV recording/playback/bounce, and real-time FFT audio telemetry.

## Connecting AI Agents via MCP

### Option 1: Streamable HTTP (Zero Setup)
Point any MCP client at:
```json
{
  "mcpServers": {
    "synth-studio": {
      "url": "http://127.0.0.1:7420/mcp"
    }
  }
}
```

### Option 2: Stdio Bridge (`ff-mcp`)
```json
{
  "mcpServers": {
    "synth-studio": {
      "command": "/path/to/FlowForge/target/release/ff-mcp",
      "env": { "FF_API_URL": "http://127.0.0.1:7420/mcp" }
    }
  }
}
```
