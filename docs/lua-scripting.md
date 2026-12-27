---
id: lua-scripting
title: Lua 5.4 Scripting & Vector UI
sidebar_position: 4
---

# Lua 5.4 Scripting & Custom Vector UI (`LuaCard`)

Every `LuaCard` runs inside a sandboxed vendored Lua 5.4 VM on every evaluation tick with live syntax error reporting.

## Input / Output API

- `inp(index)` — Read 0-based input pin value (`0..3`).
- `out(index, value)` — Write 0-based output pin value (`0..3`).
- `watch(key, value)` — Publish live diagnostic telemetry onto the node card.

## Custom Vector Drawing (`draw(v)`)

Connect a `LuaCard`'s Yellow `view` output to a `ViewCanvas` (or enable Front Panel display) to render custom gauges, bubble levels, meters, or synth displays:

- `v:clear("#10161e")`
- `v:rect(x, y, w, h, "#1e293b", "#38bdf8", 1.5)`
- `v:circle(cx, cy, r, "#0ea5e9", "#e0f2fe", 2.0)`
- `v:line(x1, y1, x2, y2, "#38bdf8", 2.0)`
- `v:text(x, y, "READY", "#e2e8f0", 14)`
