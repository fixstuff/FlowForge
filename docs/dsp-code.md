---
id: dsp-code
title: 48 kHz DSP Code VM
sidebar_position: 3
---

# 48 kHz DSP Code VM (`DspCodeCard`)

Write custom sample-by-sample DSP algorithms directly on the schematic canvas. Code compiles on edit into a flat zero-allocation stack bytecode VM that executes inside the real-time audio callback.

## Built-In Registers

| Register | Access | Description |
| :--- | :--- | :--- |
| `in1`, `in2` | Read | Blue mono audio inputs 1 & 2 |
| `p1`, `p2` | Read | Green real-time control inputs (from Knobs, LFOs, Lua, or API) |
| `sr` | Read | Current audio sample rate in Hz (e.g. `48000`) |
| `t` | Read | Running node time in seconds |
| `s0`, `s1`, `s2`, `s3` | Read/Write | Persistent per-sample state registers (for filters, integrators, phase accumulators) |
| `out` | Write | Final output sample for this tick |

## Built-In Functions

`sin(x)`, `cos(x)`, `tanh(x)`, `abs(x)`, `sqrt(x)`, `floor(x)`, `fract(x)`, `sign(x)`, `min(a,b)`, `max(a,b)`, `pow(a,b)`, `clamp(x,lo,hi)`

## Example — Warm Waveshaper + One-Pole Low-Pass

```text
s0 = s0 + (in1 - s0) * clamp(0.05 + p1 * 0.4, 0.01, 0.99);
out = tanh(s0 * (1.0 + p2 * 6.0));
```
