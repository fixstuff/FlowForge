//! Complete machine-readable + human-readable Function & Component Dictionary.
//!
//! Exposed via `GET /api/dictionary`, MCP tool `dictionary_get`, and the
//! built-in Docusaurus-style Docs Portal (`/docs`) so any AI agent or user
//! can discover every component, pin, parameter, DSP Code function, Lua draw
//! primitive, and music helper from one source of truth.

use serde::Serialize;

use crate::audio::{DriveMode, FilterMode, OscWave};
use crate::brand::{APP_NAME, APP_TAGLINE, APP_VERSION, FILE_EXT};
use crate::graph::{catalog, ArpMode, Vec2};

#[derive(Debug, Clone, Serialize)]
pub struct PinDoc {
    pub index: usize,
    pub name: String,
    pub pin_type: &'static str,
    pub badge: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct ComponentDoc {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub summary: &'static str,
    pub inputs: Vec<PinDoc>,
    pub outputs: Vec<PinDoc>,
    pub panel_default: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FunctionDoc {
    pub name: &'static str,
    pub signature: &'static str,
    pub domain: &'static str,
    pub description: &'static str,
    pub example: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct EnumDoc {
    pub name: &'static str,
    pub values: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FunctionDictionary {
    pub app_name: &'static str,
    pub version: &'static str,
    pub tagline: &'static str,
    pub file_ext: &'static str,
    pub domains: Vec<(&'static str, &'static str, &'static str)>,
    pub enums: Vec<EnumDoc>,
    pub components: Vec<ComponentDoc>,
    pub dsp_code_registers: Vec<FunctionDoc>,
    pub dsp_code_functions: Vec<FunctionDoc>,
    pub lua_api_functions: Vec<FunctionDoc>,
    pub music_helpers: Vec<FunctionDoc>,
}

pub fn build_function_dictionary() -> FunctionDictionary {
    let components = catalog()
        .iter()
        .map(|item| {
            let sample = (item.builder)(Vec2::new(0.0, 0.0));
            let inputs = sample
                .input_pins()
                .into_iter()
                .enumerate()
                .map(|(i, p)| PinDoc {
                    index: i,
                    name: p.name,
                    pin_type: p.ty.display_name(),
                    badge: p.ty.short_label(),
                })
                .collect();
            let outputs = sample
                .output_pins()
                .into_iter()
                .enumerate()
                .map(|(i, p)| PinDoc {
                    index: i,
                    name: p.name,
                    pin_type: p.ty.display_name(),
                    badge: p.ty.short_label(),
                })
                .collect();
            ComponentDoc {
                id: item.id,
                name: item.name,
                category: item.category.label(),
                summary: item.summary,
                inputs,
                outputs,
                panel_default: sample.show_on_panel,
            }
        })
        .collect();

    let enums = vec![
        EnumDoc {
            name: "OscWave",
            values: OscWave::ALL.iter().map(|w| w.label()).collect(),
        },
        EnumDoc {
            name: "FilterMode",
            values: FilterMode::ALL.iter().map(|m| m.label()).collect(),
        },
        EnumDoc {
            name: "DriveMode",
            values: DriveMode::ALL.iter().map(|m| m.label()).collect(),
        },
        EnumDoc {
            name: "ArpMode",
            values: ArpMode::ALL.iter().map(|m| m.label()).collect(),
        },
    ];

    let dsp_code_registers = vec![
        FunctionDoc {
            name: "in1, in2",
            signature: "f32 (read)",
            domain: "DSP Code (48 kHz)",
            description: "Blue mono audio inputs (-1.0 to 1.0).",
            example: "out = (in1 + in2) * 0.5",
        },
        FunctionDoc {
            name: "p1, p2",
            signature: "f32 (read)",
            domain: "DSP Code (48 kHz)",
            description: "Green control parameter inputs from wired Knobs/Sliders/LFOs.",
            example: "out = tanh(in1 * (1.0 + p1 * 8.0))",
        },
        FunctionDoc {
            name: "s0, s1, s2, s3",
            signature: "f32 (read/write persistent)",
            domain: "DSP Code (48 kHz)",
            description: "Persistent per-node state registers preserved across every sample (ideal for 1-pole filters, integrators, phase accumulators).",
            example: "s0 = s0 + (in1 - s0) * clamp(p1, 0.01, 0.99)\nout = s0",
        },
        FunctionDoc {
            name: "sr, t",
            signature: "f32 (read)",
            domain: "DSP Code (48 kHz)",
            description: "Current audio sample rate in Hz (e.g. 44100/48000) and monotonic time in seconds.",
            example: "out = sin(tau * 220.0 * t) * 0.4",
        },
        FunctionDoc {
            name: "out",
            signature: "f32 (write)",
            domain: "DSP Code (48 kHz)",
            description: "Final Blue mono audio sample output (automatically sanitized & soft-clamped).",
            example: "out = in1 * 0.8",
        },
    ];

    let dsp_code_functions = vec![
        FunctionDoc { name: "sin(x)", signature: "sin(f32) -> f32", domain: "DSP Code", description: "Sine in radians.", example: "out = sin(in1 * pi)" },
        FunctionDoc { name: "cos(x)", signature: "cos(f32) -> f32", domain: "DSP Code", description: "Cosine in radians.", example: "out = in1 * cos(tau * 4.0 * t)" },
        FunctionDoc { name: "tanh(x)", signature: "tanh(f32) -> f32", domain: "DSP Code", description: "Smooth analog-style hyperbolic tangent soft clipper.", example: "out = tanh(in1 * 4.0)" },
        FunctionDoc { name: "abs(x)", signature: "abs(f32) -> f32", domain: "DSP Code", description: "Absolute value (full-wave rectifier).", example: "out = abs(in1) * 2.0 - 1.0" },
        FunctionDoc { name: "sqrt(x)", signature: "sqrt(f32) -> f32", domain: "DSP Code", description: "Safe square root (clamps negative inputs to 0).", example: "out = sign(in1) * sqrt(abs(in1))" },
        FunctionDoc { name: "floor(x)", signature: "floor(f32) -> f32", domain: "DSP Code", description: "Round down (great for bitcrushers!).", example: "steps = 8.0\nout = floor(in1 * steps) / steps" },
        FunctionDoc { name: "fract(x)", signature: "fract(f32) -> f32", domain: "DSP Code", description: "Fractional part (ideal for sawtooth phase wrap).", example: "s0 = fract(s0 + 110.0 / sr)\nout = s0 * 2.0 - 1.0" },
        FunctionDoc { name: "sign(x)", signature: "sign(f32) -> f32", domain: "DSP Code", description: "Returns -1, 0, or +1.", example: "out = sign(in1) * 0.4" },
        FunctionDoc { name: "min(a, b)", signature: "min(f32, f32) -> f32", domain: "DSP Code", description: "Minimum of two values.", example: "out = min(in1, 0.5)" },
        FunctionDoc { name: "max(a, b)", signature: "max(f32, f32) -> f32", domain: "DSP Code", description: "Maximum of two values.", example: "out = max(in1, -0.5)" },
        FunctionDoc { name: "clamp(x, lo, hi)", signature: "clamp(f32, f32, f32) -> f32", domain: "DSP Code", description: "Clamp x into [lo, hi].", example: "out = clamp(in1 * 3.0, -0.8, 0.8)" },
        FunctionDoc { name: "pow(a, b)", signature: "pow(f32, f32) -> f32", domain: "DSP Code", description: "Raise a to power b.", example: "out = sign(in1) * pow(abs(in1), 0.6)" },
    ];

    let lua_api_functions = vec![
        FunctionDoc { name: "inp[i]", signature: "table (1-indexed)", domain: "Lua 5.4 Card", description: "Read incoming wired pin values (numbers, strings, booleans).", example: "local freq = tonumber(inp[1]) or 440" },
        FunctionDoc { name: "out[i]", signature: "table (1-indexed)", domain: "Lua 5.4 Card", description: "Write values to output pins.", example: "out[1] = freq * 2" },
        FunctionDoc { name: "watch(label, val)", signature: "watch(string, any)", domain: "Lua 5.4 Card", description: "Display live readout in the card footer.", example: "watch(\"hz\", string.format(\"%.1f\", freq))" },
        FunctionDoc { name: "draw(v) -> v:clear", signature: "v:clear(hex_color)", domain: "Lua Vector View", description: "Fill Display Window background with hex color.", example: "v:clear(\"#0e1926\")" },
        FunctionDoc { name: "v:rect / v:round_rect", signature: "v:round_rect(x, y, w, h, r, hex, fill, stroke)", domain: "Lua Vector View", description: "Draw rectangle or rounded rectangle in 240x200 virtual coords.", example: "v:round_rect(8, 8, 224, 184, 10, \"#1c334d\", false, 2)" },
        FunctionDoc { name: "v:circle / v:arc / v:line", signature: "v:arc(cx, cy, r, start_deg, end_deg, width, hex)", domain: "Lua Vector View", description: "Draw gauges, dials, needles, and indicators.", example: "v:circle(120, 100, 60, \"#38e06c\", false, 2)" },
        FunctionDoc { name: "v:text", signature: "v:text(x, y, str, size, hex, center)", domain: "Lua Vector View", description: "Draw label text onto Display Window.", example: "v:text(120, 180, \"LIVE\", 14, \"#ffffff\", true)" },
    ];

    let music_helpers = vec![
        FunctionDoc { name: "Note Names", signature: "\"C3\", \"F#4\", \"Bb2\", \"-\" (rest)", domain: "Music API / MCP", description: "Accepted anywhere MIDI note numbers are used (sequencer_set, midi_play_notes). C4 = MIDI 60, A4 = MIDI 69 (440 Hz).", example: "[\"C3\", \"-\", \"C4\", \"D#3\", \"-\", \"G3\"]" },
        FunctionDoc { name: "Scale & Chord Names", signature: "\"major\", \"minor\", \"dorian\", \"phrygian\", \"pentatonic\", \"blues\"", domain: "Music API / MCP", description: "Used by `music_generate_sequence` to compose instant musical 16-step acid/arp patterns by root + scale + style.", example: "{\"root\":\"C3\",\"scale\":\"minor\",\"style\":\"acid\",\"bpm\":128}" },
    ];

    FunctionDictionary {
        app_name: APP_NAME,
        version: APP_VERSION,
        tagline: APP_TAGLINE,
        file_ext: FILE_EXT,
        domains: vec![
            ("Green", "F / I / B / S / T", "Deterministic event & control dataflow"),
            ("Yellow", "V", "Vector graphics emitted by Lua draw(v) into Display Windows"),
            ("Red", "M", "MIDI note & sequence events (Keyboard, Step Sequencer, Arpeggiator)"),
            ("White", "W", "8-voice polyphonic audio stream (PolyOsc, PolyFilter, PolyADSR)"),
            ("Blue", "~", "44.1/48 kHz mono real-time audio DSP & FX stream"),
        ],
        enums,
        components,
        dsp_code_registers,
        dsp_code_functions,
        lua_api_functions,
        music_helpers,
    }
}
