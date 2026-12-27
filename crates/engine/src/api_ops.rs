//! Unified Operation Registry, OpenAPI 3.1 Generator, Music Helpers, and MCP JSON-RPC 2.0 Dispatcher.
//!
//! ONE single source of truth drives:
//! - REST JSON API (`/api/*`)
//! - OpenAPI 3.1 spec (`/openapi.json`, Huma-style)
//! - Built-in interactive Docs Portal (`/docs`)
//! - MCP Server (`POST /mcp` Streamable HTTP + `ff-mcp` stdio)

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value as JsonValue};

use crate::audio::{AudioEngine, AudioTelemetry, DriveMode, FilterMode, OscWave};
use crate::brand::{APP_NAME, APP_TAGLINE, APP_VERSION};
use crate::demo::{
    starter_bench_io_demo, starter_inclinometer_demo, starter_poly_synth_demo, starter_synth_demo,
    starter_workstation_demo,
};
use crate::dictionary::build_function_dictionary;
use crate::dsp_code::compile_dsp_code;
use crate::eval::evaluate_schematic;
use crate::graph::{catalog, ArpMode, NodeId, NodeKind, Schematic, Vec2};

/// Metadata describing one typed operation exposed across REST, OpenAPI 3.1, and MCP.
#[derive(Debug, Clone, Serialize)]
pub struct OpMeta {
    pub tool_name: &'static str,
    pub method: &'static str,
    pub path: &'static str,
    pub tag: &'static str,
    pub summary: &'static str,
    pub description: &'static str,
    pub input_schema: JsonValue,
}

/// Complete registry of all operations supported by REST + OpenAPI + MCP.
pub fn operation_registry() -> Vec<OpMeta> {
    vec![
        OpMeta {
            tool_name: "studio_info",
            method: "GET",
            path: "/api/info",
            tag: "studio",
            summary: "Get live studio status, active schematic summary, audio device, and view mode",
            description: "Returns product info, active schematic title, node/wire counts, view mode, and real-time audio engine status.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "dictionary_get",
            method: "GET",
            path: "/api/dictionary",
            tag: "docs",
            summary: "Get the complete Function & Component Dictionary for AI music development",
            description: "Returns every component block, pin definitions, DSP Code VM registers/functions, Lua 5.4 draw(v) API, enum values, and music helpers.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "schematic_get",
            method: "GET",
            path: "/api/schematic",
            tag: "schematic",
            summary: "Get the complete current schematic JSON",
            description: "Returns the full serializable schematic including all modules, nodes, wires, and presets.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "schematic_new",
            method: "POST",
            path: "/api/schematic/new",
            tag: "schematic",
            summary: "Create a blank schematic",
            description: "Clears the workspace into a fresh empty schematic with the given title.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "title": {"type": "string", "description": "Title of the new schematic"}
                }
            }),
        },
        OpMeta {
            tool_name: "schematic_load_demo",
            method: "POST",
            path: "/api/schematic/demo",
            tag: "schematic",
            summary: "Load a built-in starter demo schematic",
            description: "Loads one of: workstation, poly_synth, mono_synth, inclinometer, bench_io and auto-fits the view.",
            input_schema: json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": {
                        "type": "string",
                        "enum": ["workstation", "poly_synth", "mono_synth", "inclinometer", "bench_io"]
                    }
                }
            }),
        },
        OpMeta {
            tool_name: "schematic_tidy",
            method: "POST",
            path: "/api/schematic/tidy",
            tag: "schematic",
            summary: "Auto-layout all nodes left-to-right and fit entire flow to view",
            description: "Runs topological left-to-right layout with zero overlaps and frames every node cleanly in the viewport.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "view_set",
            method: "POST",
            path: "/api/view",
            tag: "studio",
            summary: "Switch between Schematic and Front Panel view or fit canvas",
            description: "Controls whether the studio displays the Schematic canvas or the operator Front Panel.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "mode": {"type": "string", "enum": ["schematic", "front_panel"]},
                    "fit_all": {"type": "boolean"}
                }
            }),
        },
        OpMeta {
            tool_name: "node_list",
            method: "GET",
            path: "/api/nodes",
            tag: "graph",
            summary: "List all nodes in the current module with IDs, labels, pins, and live values",
            description: "Inspect every node on the active schematic including parameter values, pin indices, and live outputs.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "node_add",
            method: "POST",
            path: "/api/nodes",
            tag: "graph",
            summary: "Add a component from the catalog onto the schematic",
            description: "Creates a new node by catalog_id (see dictionary_get, e.g. 'knob', 'poly_osc', 'audio_reverb', 'step_sequencer', 'dsp_code_card', 'lua_card').",
            input_schema: json!({
                "type": "object",
                "required": ["catalog_id"],
                "properties": {
                    "catalog_id": {"type": "string", "description": "Component catalog ID (e.g. 'poly_osc', 'audio_reverb', 'knob')"},
                    "label": {"type": "string", "description": "Optional custom label"},
                    "x": {"type": "number", "description": "Canvas X coordinate"},
                    "y": {"type": "number", "description": "Canvas Y coordinate"},
                    "show_on_panel": {"type": "boolean"}
                }
            }),
        },
        OpMeta {
            tool_name: "node_update",
            method: "PUT",
            path: "/api/nodes/update",
            tag: "graph",
            summary: "Update any node's live parameters, code, waveform, filter mode, or position",
            description: "Target a node by `id` or `label` and update live parameters such as value, min, max, unit, waveform, filter_mode, drive_mode, cutoff_hz, resonance, attack_ms, decay_ms, sustain, release_ms, drive, room_size, damping, mix, delay_ms, feedback, rate_hz, depth_ms, muted, code, enabled, show_on_panel, x, y.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "id": {"type": "integer", "description": "Target node ID (or use label)"},
                    "label": {"type": "string", "description": "Target node label (case-insensitive match if id omitted)"},
                    "new_label": {"type": "string"},
                    "value": {"type": "number"},
                    "min": {"type": "number"},
                    "max": {"type": "number"},
                    "unit": {"type": "string"},
                    "state": {"type": "boolean"},
                    "text": {"type": "string"},
                    "waveform": {"type": "string", "enum": ["Sine", "Saw", "Square", "Tri"]},
                    "filter_mode": {"type": "string", "enum": ["LP", "BP", "HP"]},
                    "drive_mode": {"type": "string", "enum": ["Soft", "Tube", "Hard", "Fold"]},
                    "arp_mode": {"type": "string", "enum": ["Up", "Down", "Up/Dn", "Rand"]},
                    "freq": {"type": "number"},
                    "semitones": {"type": "number"},
                    "detune_cents": {"type": "number"},
                    "gain": {"type": "number"},
                    "cutoff_hz": {"type": "number"},
                    "resonance": {"type": "number"},
                    "env_amt_hz": {"type": "number"},
                    "attack_ms": {"type": "number"},
                    "decay_ms": {"type": "number"},
                    "sustain": {"type": "number"},
                    "release_ms": {"type": "number"},
                    "drive": {"type": "number"},
                    "room_size": {"type": "number"},
                    "damping": {"type": "number"},
                    "delay_ms": {"type": "number"},
                    "feedback": {"type": "number"},
                    "rate_hz": {"type": "number"},
                    "depth_ms": {"type": "number"},
                    "mix": {"type": "number"},
                    "muted": {"type": "boolean"},
                    "enabled": {"type": "boolean"},
                    "code": {"type": "string", "description": "Live Lua 5.4 or 48 kHz DSP Code source"},
                    "show_on_panel": {"type": "boolean"},
                    "x": {"type": "number"},
                    "y": {"type": "number"}
                }
            }),
        },
        OpMeta {
            tool_name: "node_delete",
            method: "DELETE",
            path: "/api/nodes/delete",
            tag: "graph",
            summary: "Delete a node and its connected wires",
            description: "Removes a node by ID or label.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "id": {"type": "integer"},
                    "label": {"type": "string"}
                }
            }),
        },
        OpMeta {
            tool_name: "wire_connect",
            method: "POST",
            path: "/api/wires",
            tag: "graph",
            summary: "Connect an output pin to an input pin",
            description: "Creates a typed wire from (from_node, from_pin) to (to_node, to_pin) with full pin-type validation.",
            input_schema: json!({
                "type": "object",
                "required": ["from_node", "from_pin", "to_node", "to_pin"],
                "properties": {
                    "from_node": {"type": "integer"},
                    "from_pin": {"type": "integer"},
                    "to_node": {"type": "integer"},
                    "to_pin": {"type": "integer"}
                }
            }),
        },
        OpMeta {
            tool_name: "wire_disconnect",
            method: "DELETE",
            path: "/api/wires",
            tag: "graph",
            summary: "Disconnect a wire by wire ID or target input pin",
            description: "Removes a wire either by wire_id or by (to_node, to_pin).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "wire_id": {"type": "integer"},
                    "to_node": {"type": "integer"},
                    "to_pin": {"type": "integer"}
                }
            }),
        },
        OpMeta {
            tool_name: "midi_play_notes",
            method: "POST",
            path: "/api/midi/notes",
            tag: "music",
            summary: "Play live notes or chords on the MIDI Keyboard (or release all with [])",
            description: "Sets held notes on the active MIDI Keyboard node using note names (e.g. [\"C4\",\"E4\",\"G4\",\"B4\"]) or MIDI numbers ([60,64,67]). Pass [] to release all notes cleanly through ADSR.",
            input_schema: json!({
                "type": "object",
                "required": ["notes"],
                "properties": {
                    "node_id": {"type": "integer", "description": "Optional MidiKeyboard node ID (defaults to first)"},
                    "notes": {
                        "type": "array",
                        "items": {},
                        "description": "List of note names (\"C4\", \"D#3\") or MIDI numbers (0..127). Empty [] releases all."
                    }
                }
            }),
        },
        OpMeta {
            tool_name: "sequencer_set",
            method: "POST",
            path: "/api/sequencer",
            tag: "music",
            summary: "Program the 64-Step (4-Bar) Sequencer (BPM, length 16/32/64, play/stop, gate, steps)",
            description: "Programs any StepSequencer live! Pass `step_count` (16, 32, or 64) and `steps` as up to 64 note names or \"-\" for rest.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "node_id": {"type": "integer"},
                    "bpm": {"type": "number"},
                    "step_count": {"type": "integer", "enum": [16, 32, 64]},
                    "playing": {"type": "boolean"},
                    "gate_ratio": {"type": "number"},
                    "steps": {
                        "type": "array",
                        "items": {"type": "string"},
                        "description": "Up to 64 steps: note name like \"C3\"/\"G#3\" or \"-\" for rest"
                    }
                }
            }),
        },
        OpMeta {
            tool_name: "sequencer_save",
            method: "POST",
            path: "/api/sequencer/save",
            tag: "music",
            summary: "Save the active StepSequencer's BPM, length, and all 64 steps to a .ffseq.json file",
            description: "Writes the current sequencer pattern (BPM, step count, gate ratio, notes, gates) to disk for reuse across patches.",
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {"type": "string", "description": "Destination .ffseq.json file path"},
                    "node_id": {"type": "integer"}
                }
            }),
        },
        OpMeta {
            tool_name: "sequencer_load",
            method: "POST",
            path: "/api/sequencer/load",
            tag: "music",
            summary: "Load a saved .ffseq.json pattern into the active StepSequencer",
            description: "Loads BPM, length, gate ratio, and up to 64 steps from disk without changing the current synth sound.",
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {"type": "string", "description": "Source .ffseq.json file path"},
                    "node_id": {"type": "integer"}
                }
            }),
        },
        OpMeta {
            tool_name: "music_generate_sequence",
            method: "POST",
            path: "/api/music/generate",
            tag: "music",
            summary: "Compose a multi-bar (up to 64-step) musical progression from root, scale, style, and BPM",
            description: "Generates and loads an immediately playable 4-bar (64-step) evolving musical progression into the active StepSequencer (styles: acid, arp, bassline, techno, ambient).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "root": {"type": "string", "description": "Root note e.g. 'C3', 'F2', 'A2'"},
                    "scale": {"type": "string", "enum": ["minor", "major", "dorian", "phrygian", "pentatonic", "blues"]},
                    "style": {"type": "string", "enum": ["acid", "arp", "bassline", "techno", "ambient"]},
                    "bpm": {"type": "number"},
                    "step_count": {"type": "integer", "enum": [16, 32, 64]},
                    "play": {"type": "boolean"}
                }
            }),
        },
        OpMeta {
            tool_name: "preset_list",
            method: "GET",
            path: "/api/presets",
            tag: "presets",
            summary: "List all presets in the active PresetManager",
            description: "Returns preset names, indices, and currently active preset.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "preset_select",
            method: "POST",
            path: "/api/presets/select",
            tag: "presets",
            summary: "Recall a wireless preset by name or 0-based index",
            description: "Instantly recalls all synth parameters stored in the named or indexed preset.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "name": {"type": "string"},
                    "index": {"type": "integer"}
                }
            }),
        },
        OpMeta {
            tool_name: "preset_save",
            method: "POST",
            path: "/api/presets/save",
            tag: "presets",
            summary: "Snapshot the current live synth state as a named wireless preset",
            description: "Captures every Knob, Slider, Toggle, Oscillator, Filter, and Drive parameter into the PresetManager.",
            input_schema: json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": {"type": "string"}
                }
            }),
        },
        OpMeta {
            tool_name: "audio_status",
            method: "GET",
            path: "/api/audio",
            tag: "audio",
            summary: "Get live audio device, stereo peaks, active voices, and FFT spectrum summary",
            description: "Inspect real-time DSP telemetry from the audio thread.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "audio_mute",
            method: "POST",
            path: "/api/audio/mute",
            tag: "audio",
            summary: "Mute or unmute all Audio Out nodes",
            description: "Sets muted state on Audio Out nodes.",
            input_schema: json!({
                "type": "object",
                "required": ["muted"],
                "properties": {
                    "muted": {"type": "boolean"}
                }
            }),
        },
        OpMeta {
            tool_name: "midi_note_on",
            method: "POST",
            path: "/api/midi/note_on",
            tag: "midi",
            summary: "Polyphonic MIDI Note On (ideal for ControlForge ST / external controllers)",
            description: "Adds a note to the active MIDI Keyboard held_notes without releasing other sounding notes.",
            input_schema: json!({
                "type": "object",
                "required": ["note"],
                "properties": {
                    "note": {"description": "MIDI note number (0..127) or note name like 'C4', 'F#3'"},
                    "node_id": {"type": "integer"}
                }
            }),
        },
        OpMeta {
            tool_name: "midi_note_off",
            method: "POST",
            path: "/api/midi/note_off",
            tag: "midi",
            summary: "Polyphonic MIDI Note Off",
            description: "Releases a single held MIDI note cleanly into its ADSR release phase.",
            input_schema: json!({
                "type": "object",
                "required": ["note"],
                "properties": {
                    "note": {"description": "MIDI note number (0..127) or note name like 'C4'"},
                    "node_id": {"type": "integer"}
                }
            }),
        },
        OpMeta {
            tool_name: "midi_panic",
            method: "POST",
            path: "/api/midi/panic",
            tag: "midi",
            summary: "All Notes Off / Stop Sequencer immediately",
            description: "Releases all held notes across all MIDI Keyboards and optionally stops step sequencers.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "stop_sequencer": {"type": "boolean"}
                }
            }),
        },
        OpMeta {
            tool_name: "midi_cc",
            method: "POST",
            path: "/api/midi/cc",
            tag: "midi",
            summary: "Send a MIDI Control Change (CC 0..127) or named synth macro from ControlForge / ST",
            description: "Maps standard MIDI CCs (74=Cutoff, 71=Resonance, 73=Attack, 72=Release, 91=Reverb, 93=Chorus, 94=Drive, 7=Master Gain) or explicit `target` label directly onto live synth controls. Value may be 0..127 (MIDI) or 0.0..1.0 if normalized=true.",
            input_schema: json!({
                "type": "object",
                "required": ["value"],
                "properties": {
                    "cc": {"type": "integer", "description": "Standard MIDI CC number (74=Cutoff, 71=Reso, 73=Attack, 72=Release, 91=Reverb, 93=Chorus, 94=Drive, 7=Gain)"},
                    "target": {"type": "string", "description": "Optional knob/node label override"},
                    "value": {"type": "number", "description": "0..127 (standard MIDI CC) or 0.0..1.0 when normalized=true"},
                    "normalized": {"type": "boolean"}
                }
            }),
        },
        OpMeta {
            tool_name: "sequencer_trigger_step",
            method: "POST",
            path: "/api/sequencer/step",
            tag: "midi",
            summary: "Trigger or update a specific sequencer step (for external ST / PLC clock sync)",
            description: "Lets ControlForge ST code drive the synth clock step-by-step (step 0..15) and optionally update that step's note/gate.",
            input_schema: json!({
                "type": "object",
                "required": ["step"],
                "properties": {
                    "step": {"type": "integer", "minimum": 0, "maximum": 15},
                    "note": {"description": "Optional note name or MIDI number to write into this step"},
                    "active": {"type": "boolean", "description": "Optional gate on/off for this step"},
                    "trigger": {"type": "boolean", "description": "If true (default), jumps playhead to this step and sounds its note on MIDI"}
                }
            }),
        },
        OpMeta {
            tool_name: "record_start",
            method: "POST",
            path: "/api/record/start",
            tag: "recording",
            summary: "Start live stereo audio recording into the studio recorder buffer",
            description: "Captures live stereo synth output at full native sample rate (up to 5 minutes).",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "record_stop",
            method: "POST",
            path: "/api/record/stop",
            tag: "recording",
            summary: "Stop live audio recording (or playback)",
            description: "Stops active recording and playback and returns the recorded duration in seconds.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "record_play",
            method: "POST",
            path: "/api/record/play",
            tag: "recording",
            summary: "Play back the recorded or loaded WAV audio buffer",
            description: "Starts real-time stereo playback of the current recording or loaded WAV file.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "record_save",
            method: "POST",
            path: "/api/record/save",
            tag: "recording",
            summary: "Save the recorded stereo buffer to a standard 16-bit PCM .wav file",
            description: "Writes the current studio recording buffer to disk as a RIFF/WAVE 16-bit stereo .wav file.",
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {"type": "string", "description": "Destination .wav file path"}
                }
            }),
        },
        OpMeta {
            tool_name: "record_load",
            method: "POST",
            path: "/api/record/load",
            tag: "recording",
            summary: "Load a .wav file into the studio player (optionally auto-playing it)",
            description: "Reads a 16-bit mono/stereo .wav file, resamples to engine rate if needed, and optionally starts playback.",
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {"type": "string"},
                    "play": {"type": "boolean"}
                }
            }),
        },
        OpMeta {
            tool_name: "record_bounce",
            method: "POST",
            path: "/api/record/bounce",
            tag: "recording",
            summary: "Render N seconds of the active schematic directly to a stereo .wav file",
            description: "High-speed offline stereo bounce (runs sequencer, poly voices, FX, and DSP Code) directly to a .wav file and loads it for instant playback.",
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {"type": "string", "description": "Destination .wav file path"},
                    "seconds": {"type": "number", "description": "Duration to render in seconds (0.25..120, default 4.0)"}
                }
            }),
        },
        OpMeta {
            tool_name: "export_standalone",
            method: "POST",
            path: "/api/export/standalone",
            tag: "export",
            summary: "Export the current schematic as a standalone native executable (minus docs)",
            description: "Bundles the active schematic into a single self-contained native binary based on ff-runner (includes live REST/MCP API, excludes all docs).",
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {"type": "string", "description": "Destination executable file path"}
                }
            }),
        },
        OpMeta {
            tool_name: "export_clap",
            method: "POST",
            path: "/api/export/clap",
            tag: "export",
            summary: "Export the current synth schematic as a native .clap DAW plugin (minus docs)",
            description: "Bundles the active schematic into a standalone CLAP audio plugin ready for Bitwig, REAPER, FL Studio, Ardour, etc.",
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {"type": "string", "description": "Destination .clap file path"}
                }
            }),
        },
        OpMeta {
            tool_name: "export_vst3",
            method: "POST",
            path: "/api/export/vst3",
            tag: "export",
            summary: "Export the current synth schematic as a native .vst3 DAW plugin bundle (minus docs)",
            description: "Creates a standard Steinberg .vst3 bundle directory with the embedded schematic ready for any VST3 DAW.",
            input_schema: json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": {"type": "string", "description": "Destination .vst3 bundle directory path"}
                }
            }),
        },
        OpMeta {
            tool_name: "rt_sync_status",
            method: "GET",
            path: "/api/rt_sync",
            tag: "midi",
            summary: "Inspect the sub-millisecond UDP & POSIX shared-memory (/dev/shm) real-time sync bus",
            description: "Returns bound UDP port, /dev/shm mmap file path, exact C-ABI byte offsets for ControlForge/stvm/rtbc, and live RX/TX counters.",
            input_schema: json!({"type": "object", "properties": {}}),
        },
        OpMeta {
            tool_name: "rt_sync_telemetry_target",
            method: "POST",
            path: "/api/rt_sync/telemetry_target",
            tag: "midi",
            summary: "Set or clear a UDP target (host:port) for real-time audio-callback telemetry push",
            description: "Pushes live JSON peaks, bass/mid/high FFT bands, active voices, and sequencer step over UDP directly from the audio thread.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "target": {"type": "string", "description": "UDP destination e.g. '127.0.0.1:7428', or empty string to disable"}
                }
            }),
        },
    ]
}

/// Generate a full Huma-style **OpenAPI 3.1.0** specification directly from `operation_registry()`.
pub fn build_openapi_spec(base_url: &str) -> JsonValue {
    let mut paths = serde_json::Map::new();
    for op in operation_registry() {
        let method_lower = op.method.to_ascii_lowercase();
        let mut op_obj = json!({
            "operationId": op.tool_name,
            "summary": op.summary,
            "description": op.description,
            "tags": [op.tag],
            "responses": {
                "200": {
                    "description": "OK",
                    "content": {
                        "application/json": {
                            "schema": {"type": "object"}
                        }
                    }
                },
                "400": {
                    "description": "Bad Request",
                    "content": {
                        "application/json": {
                            "schema": {
                                "type": "object",
                                "properties": { "error": { "type": "string" } }
                            }
                        }
                    }
                }
            }
        });
        if op.method != "GET" {
            op_obj["requestBody"] = json!({
                "required": false,
                "content": {
                    "application/json": {
                        "schema": op.input_schema
                    }
                }
            });
        }
        let entry = paths
            .entry(op.path.to_string())
            .or_insert_with(|| json!({}));
        if let Some(map) = entry.as_object_mut() {
            map.insert(method_lower, op_obj);
        }
    }

    json!({
        "openapi": "3.1.0",
        "info": {
            "title": format!("{} Live Music & Dataflow API", APP_NAME),
            "version": APP_VERSION,
            "description": format!("{} — Huma-style self-describing REST API + MCP Server + Function Dictionary.", APP_TAGLINE),
            "license": { "name": "FlowForge Non-Commercial License (see LICENSE)" }
        },
        "servers": [
            { "url": base_url, "description": "Live local studio instance" }
        ],
        "paths": paths
    })
}

/// Parse note names like "C4", "D#3", "Bb2", "F#5" or raw integer strings ("60") into MIDI 0..127.
pub fn parse_note_name(s: &str) -> Option<u8> {
    let t = s.trim();
    if t.is_empty() || t == "-" || t.eq_ignore_ascii_case("rest") {
        return None;
    }
    if let Ok(n) = t.parse::<u8>() {
        return Some(n.min(127));
    }
    let bytes = t.as_bytes();
    let base: i32 = match (bytes[0] as char).to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let mut idx = 1;
    let mut accidental = 0i32;
    if idx < bytes.len() {
        match bytes[idx] as char {
            '#' => {
                accidental = 1;
                idx += 1;
            }
            'b' | 'B' => {
                accidental = -1;
                idx += 1;
            }
            _ => {}
        }
    }
    let oct: i32 = t[idx..].parse().ok()?;
    let midi = (oct + 1) * 12 + base + accidental;
    if (0..=127).contains(&midi) {
        Some(midi as u8)
    } else {
        None
    }
}

/// Studio state view passed into `execute_operation` so both REST and MCP
/// execute identically against the live running studio.
pub struct LiveContext<'a> {
    pub schematic: &'a mut Schematic,
    pub nav_path: &'a mut Vec<NodeId>,
    pub audio: &'a AudioTelemetry,
    pub audio_engine: &'a mut AudioEngine,
    pub is_front_panel: &'a mut bool,
    pub pending_fit_view: &'a mut bool,
    pub status_msg: &'a mut String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpResponse {
    pub status: u16,
    pub body: JsonValue,
}

impl OpResponse {
    pub fn ok(body: JsonValue) -> Self {
        Self { status: 200, body }
    }
    pub fn err(status: u16, msg: impl Into<String>) -> Self {
        Self {
            status,
            body: json!({ "error": msg.into() }),
        }
    }
}

/// Execute any registered operation by `tool_name` with JSON arguments.
/// Used identically by REST (`/api/*`), Streamable HTTP MCP (`/mcp`), and tests!
pub fn execute_operation(ctx: &mut LiveContext<'_>, tool: &str, args: &JsonValue) -> OpResponse {
    match tool {
        "studio_info" => {
            let m = ctx
                .schematic
                .module_at(ctx.nav_path)
                .unwrap_or(&ctx.schematic.root);
            OpResponse::ok(json!({
                "app_name": APP_NAME,
                "version": APP_VERSION,
                "title": ctx.schematic.title,
                "active_module": m.name,
                "view_mode": if *ctx.is_front_panel { "front_panel" } else { "schematic" },
                "nodes": m.nodes.len(),
                "wires": m.wires.len(),
                "audio": {
                    "device": ctx.audio.device_name,
                    "sample_rate": ctx.audio.sample_rate,
                    "active": ctx.audio.active,
                }
            }))
        }

        "dictionary_get" => OpResponse::ok(serde_json::to_value(build_function_dictionary()).unwrap()),

        "schematic_get" => OpResponse::ok(serde_json::to_value(&*ctx.schematic).unwrap()),

        "schematic_new" => {
            let title = args
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("Untitled");
            *ctx.schematic = Schematic::new(title);
            ctx.nav_path.clear();
            *ctx.pending_fit_view = true;
            *ctx.status_msg = format!("AI created blank schematic '{}'", title);
            OpResponse::ok(json!({ "ok": true, "title": title }))
        }

        "schematic_load_demo" => {
            let name = args.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let sc = match name {
                "workstation" => starter_workstation_demo(),
                "poly_synth" => starter_poly_synth_demo(),
                "mono_synth" => starter_synth_demo(),
                "inclinometer" => starter_inclinometer_demo(),
                "bench_io" => starter_bench_io_demo(),
                _ => {
                    return OpResponse::err(
                        400,
                        "Unknown demo name; expected workstation, poly_synth, mono_synth, inclinometer, or bench_io",
                    )
                }
            };
            let title = sc.title.clone();
            *ctx.schematic = sc;
            ctx.nav_path.clear();
            *ctx.pending_fit_view = true;
            evaluate_schematic(ctx.schematic, 0.016);
            *ctx.status_msg = format!("Loaded demo: {}", title);
            OpResponse::ok(json!({ "ok": true, "demo": name, "title": title }))
        }

        "schematic_tidy" => {
            if let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) {
                m.auto_layout();
            }
            *ctx.pending_fit_view = true;
            *ctx.status_msg = "Auto-laid out flow and fitted to view.".into();
            OpResponse::ok(json!({ "ok": true }))
        }

        "view_set" => {
            if let Some(mode) = args.get("mode").and_then(|v| v.as_str()) {
                match mode {
                    "front_panel" => *ctx.is_front_panel = true,
                    "schematic" => *ctx.is_front_panel = false,
                    _ => return OpResponse::err(400, "mode must be 'schematic' or 'front_panel'"),
                }
            }
            if args.get("fit_all").and_then(|v| v.as_bool()).unwrap_or(false) {
                *ctx.pending_fit_view = true;
            }
            OpResponse::ok(json!({
                "ok": true,
                "mode": if *ctx.is_front_panel { "front_panel" } else { "schematic" }
            }))
        }

        "node_list" => {
            let m = ctx
                .schematic
                .module_at(ctx.nav_path)
                .unwrap_or(&ctx.schematic.root);
            let list: Vec<JsonValue> = m
                .nodes
                .iter()
                .map(|n| {
                    json!({
                        "id": n.id,
                        "label": n.label,
                        "pos": { "x": n.pos.x, "y": n.pos.y },
                        "size": { "w": n.size.x, "h": n.size.y },
                        "show_on_panel": n.show_on_panel,
                        "kind": n.kind,
                        "inputs": n.input_pins().into_iter().enumerate().map(|(i, p)| json!({"index": i, "name": p.name, "type": p.ty.display_name()})).collect::<Vec<_>>(),
                        "outputs": n.output_pins().into_iter().enumerate().map(|(i, p)| json!({"index": i, "name": p.name, "type": p.ty.display_name()})).collect::<Vec<_>>(),
                    })
                })
                .collect();
            let wires: Vec<JsonValue> = m
                .wires
                .iter()
                .map(|w| json!({"id": w.id, "from_node": w.from_node, "from_pin": w.from_pin, "to_node": w.to_node, "to_pin": w.to_pin}))
                .collect();
            OpResponse::ok(json!({ "module": m.name, "nodes": list, "wires": wires }))
        }

        "node_add" => {
            let cat_id = match args.get("catalog_id").and_then(|v| v.as_str()) {
                Some(s) => s,
                None => return OpResponse::err(400, "catalog_id is required"),
            };
            let Some(item) = catalog().iter().find(|c| c.id.eq_ignore_ascii_case(cat_id)) else {
                return OpResponse::err(400, format!("Unknown catalog_id '{}'", cat_id));
            };
            let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(120.0) as f32;
            let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(120.0) as f32;
            let mut node = (item.builder)(Vec2::new(x, y));
            if let Some(lbl) = args.get("label").and_then(|v| v.as_str()) {
                node.label = lbl.to_string();
            }
            if let Some(sp) = args.get("show_on_panel").and_then(|v| v.as_bool()) {
                node.show_on_panel = sp;
            }
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let id = m.add_node(node);
            let inputs = m.node(id).unwrap().input_pins();
            let outputs = m.node(id).unwrap().output_pins();
            *ctx.status_msg = format!("AI added {} (#{})", item.name, id);
            OpResponse::ok(json!({
                "ok": true,
                "id": id,
                "catalog_id": item.id,
                "inputs": inputs,
                "outputs": outputs
            }))
        }

        "node_update" => {
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let target_id = resolve_node_id(m, args);
            let Some(nid) = target_id else {
                return OpResponse::err(404, "Node not found (supply valid id or label)");
            };
            let Some(node) = m.node_mut(nid) else {
                return OpResponse::err(404, "Node not found");
            };

            if let Some(nl) = args.get("new_label").and_then(|v| v.as_str()) {
                node.label = nl.to_string();
            }
            if let Some(sp) = args.get("show_on_panel").and_then(|v| v.as_bool()) {
                node.show_on_panel = sp;
            }
            if let Some(x) = args.get("x").and_then(|v| v.as_f64()) {
                node.pos.x = x as f32;
            }
            if let Some(y) = args.get("y").and_then(|v| v.as_f64()) {
                node.pos.y = y as f32;
            }

            let mut compile_status: Option<String> = None;
            match &mut node.kind {
                NodeKind::Knob { value, min, max, unit } => {
                    if let Some(v) = args.get("min").and_then(|v| v.as_f64()) { *min = v; }
                    if let Some(v) = args.get("max").and_then(|v| v.as_f64()) { *max = v; }
                    if let Some(u) = args.get("unit").and_then(|v| v.as_str()) { *unit = u.to_string(); }
                    if let Some(v) = args.get("value").and_then(|v| v.as_f64()) {
                        *value = v.clamp(*min, *max);
                    }
                }
                NodeKind::Slider { value, min, max } => {
                    if let Some(v) = args.get("min").and_then(|v| v.as_f64()) { *min = v; }
                    if let Some(v) = args.get("max").and_then(|v| v.as_f64()) { *max = v; }
                    if let Some(v) = args.get("value").and_then(|v| v.as_f64()) {
                        *value = v.clamp(*min, *max);
                    }
                }
                NodeKind::Toggle { state } => {
                    if let Some(b) = args.get("state").and_then(|v| v.as_bool()) { *state = b; }
                }
                NodeKind::EditBox { text } | NodeKind::Label { text, .. } => {
                    if let Some(t) = args.get("text").and_then(|v| v.as_str()) { *text = t.to_string(); }
                }
                NodeKind::AudioOsc { waveform, freq, gain } => {
                    if let Some(w) = parse_wave(args) { *waveform = w; }
                    if let Some(f) = args.get("freq").and_then(|v| v.as_f64()) { *freq = f; }
                    if let Some(g) = args.get("gain").and_then(|v| v.as_f64()) { *gain = g; }
                }
                NodeKind::PolyOsc { waveform, semitones, detune_cents, gain } => {
                    if let Some(w) = parse_wave(args) { *waveform = w; }
                    if let Some(s) = args.get("semitones").and_then(|v| v.as_f64()) { *semitones = s; }
                    if let Some(d) = args.get("detune_cents").and_then(|v| v.as_f64()) { *detune_cents = d; }
                    if let Some(g) = args.get("gain").and_then(|v| v.as_f64()) { *gain = g; }
                }
                NodeKind::AudioFilter { mode, cutoff_hz, resonance } => {
                    if let Some(fm) = parse_filter(args) { *mode = fm; }
                    if let Some(c) = args.get("cutoff_hz").and_then(|v| v.as_f64()) { *cutoff_hz = c; }
                    if let Some(r) = args.get("resonance").and_then(|v| v.as_f64()) { *resonance = r; }
                }
                NodeKind::PolyFilter { mode, cutoff_hz, resonance, env_amt_hz } => {
                    if let Some(fm) = parse_filter(args) { *mode = fm; }
                    if let Some(c) = args.get("cutoff_hz").and_then(|v| v.as_f64()) { *cutoff_hz = c; }
                    if let Some(r) = args.get("resonance").and_then(|v| v.as_f64()) { *resonance = r; }
                    if let Some(e) = args.get("env_amt_hz").and_then(|v| v.as_f64()) { *env_amt_hz = e; }
                }
                NodeKind::PolyAdsr { attack_ms, decay_ms, sustain, release_ms } => {
                    if let Some(v) = args.get("attack_ms").and_then(|v| v.as_f64()) { *attack_ms = v; }
                    if let Some(v) = args.get("decay_ms").and_then(|v| v.as_f64()) { *decay_ms = v; }
                    if let Some(v) = args.get("sustain").and_then(|v| v.as_f64()) { *sustain = v; }
                    if let Some(v) = args.get("release_ms").and_then(|v| v.as_f64()) { *release_ms = v; }
                }
                NodeKind::AudioDrive { mode, drive, mix } => {
                    if let Some(dm) = parse_drive(args) { *mode = dm; }
                    if let Some(v) = args.get("drive").and_then(|v| v.as_f64()) { *drive = v; }
                    if let Some(v) = args.get("mix").and_then(|v| v.as_f64()) { *mix = v; }
                }
                NodeKind::AudioChorus { rate_hz, depth_ms, mix } => {
                    if let Some(v) = args.get("rate_hz").and_then(|v| v.as_f64()) { *rate_hz = v; }
                    if let Some(v) = args.get("depth_ms").and_then(|v| v.as_f64()) { *depth_ms = v; }
                    if let Some(v) = args.get("mix").and_then(|v| v.as_f64()) { *mix = v; }
                }
                NodeKind::AudioReverb { room_size, damping, mix } => {
                    if let Some(v) = args.get("room_size").and_then(|v| v.as_f64()) { *room_size = v; }
                    if let Some(v) = args.get("damping").and_then(|v| v.as_f64()) { *damping = v; }
                    if let Some(v) = args.get("mix").and_then(|v| v.as_f64()) { *mix = v; }
                }
                NodeKind::AudioDelay { delay_ms, feedback, mix } => {
                    if let Some(v) = args.get("delay_ms").and_then(|v| v.as_f64()) { *delay_ms = v; }
                    if let Some(v) = args.get("feedback").and_then(|v| v.as_f64()) { *feedback = v; }
                    if let Some(v) = args.get("mix").and_then(|v| v.as_f64()) { *mix = v; }
                }
                NodeKind::AudioOut { gain, muted } => {
                    if let Some(v) = args.get("gain").and_then(|v| v.as_f64()) { *gain = v; }
                    if let Some(b) = args.get("muted").and_then(|v| v.as_bool()) { *muted = b; }
                }
                NodeKind::MidiArp { mode, enabled, .. } => {
                    if let Some(am) = parse_arp(args) { *mode = am; }
                    if let Some(b) = args.get("enabled").and_then(|v| v.as_bool()) { *enabled = b; }
                }
                NodeKind::DspCodeCard { code, enabled, last_error } => {
                    if let Some(c) = args.get("code").and_then(|v| v.as_str()) {
                        *code = c.to_string();
                        match compile_dsp_code(code) {
                            Ok(_) => {
                                *last_error = None;
                                compile_status = Some("compiled OK".into());
                            }
                            Err(e) => {
                                *last_error = Some(e.clone());
                                compile_status = Some(format!("compile error: {}", e));
                            }
                        }
                    }
                    if let Some(b) = args.get("enabled").and_then(|v| v.as_bool()) { *enabled = b; }
                }
                NodeKind::LuaCard { code, enabled, .. } => {
                    if let Some(c) = args.get("code").and_then(|v| v.as_str()) {
                        *code = c.to_string();
                    }
                    if let Some(b) = args.get("enabled").and_then(|v| v.as_bool()) { *enabled = b; }
                }
                _ => {}
            }

            let label = node.label.clone();
            evaluate_schematic(ctx.schematic, 0.016);
            OpResponse::ok(json!({
                "ok": true,
                "id": nid,
                "label": label,
                "compile_status": compile_status
            }))
        }

        "node_delete" => {
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let Some(nid) = resolve_node_id(m, args) else {
                return OpResponse::err(404, "Node not found");
            };
            m.remove_node(nid);
            OpResponse::ok(json!({ "ok": true, "deleted_id": nid }))
        }

        "wire_connect" => {
            let fn_id = args.get("from_node").and_then(|v| v.as_u64());
            let fp = args.get("from_pin").and_then(|v| v.as_u64());
            let tn_id = args.get("to_node").and_then(|v| v.as_u64());
            let tp = args.get("to_pin").and_then(|v| v.as_u64());
            let (Some(fn_id), Some(fp), Some(tn_id), Some(tp)) = (fn_id, fp, tn_id, tp) else {
                return OpResponse::err(400, "from_node, from_pin, to_node, to_pin are required");
            };
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            match m.connect(fn_id, fp as usize, tn_id, tp as usize) {
                Ok(wid) => OpResponse::ok(json!({ "ok": true, "wire_id": wid })),
                Err(e) => OpResponse::err(400, e),
            }
        }

        "wire_disconnect" => {
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            if let Some(wid) = args.get("wire_id").and_then(|v| v.as_u64()) {
                m.remove_wire(wid);
                return OpResponse::ok(json!({ "ok": true, "removed_wire": wid }));
            }
            if let (Some(tn), Some(tp)) = (
                args.get("to_node").and_then(|v| v.as_u64()),
                args.get("to_pin").and_then(|v| v.as_u64()),
            ) {
                m.disconnect_input(tn, tp as usize);
                return OpResponse::ok(json!({ "ok": true }));
            }
            OpResponse::err(400, "Provide wire_id or (to_node, to_pin)")
        }

        "midi_play_notes" => {
            let Some(arr) = args.get("notes").and_then(|v| v.as_array()) else {
                return OpResponse::err(400, "notes array is required");
            };
            let mut notes = Vec::new();
            for item in arr {
                if let Some(n) = item.as_u64() {
                    notes.push((n as u8).min(127));
                } else if let Some(s) = item.as_str() {
                    if let Some(n) = parse_note_name(s) {
                        notes.push(n);
                    }
                }
            }
            let target_id = args.get("node_id").and_then(|v| v.as_u64());
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let found = m.nodes.iter_mut().find(|n| {
                matches!(n.kind, NodeKind::MidiKeyboard { .. })
                    && target_id.map(|id| n.id == id).unwrap_or(true)
            });
            let Some(kbd) = found else {
                return OpResponse::err(404, "No MidiKeyboard node in active module");
            };
            if let NodeKind::MidiKeyboard {
                held_notes,
                last_note,
                ..
            } = &mut kbd.kind
            {
                *held_notes = notes.clone();
                if let Some(&last) = notes.last() {
                    *last_note = Some(last);
                }
            }
            *ctx.status_msg = format!("AI playing MIDI notes: {:?}", notes);
            OpResponse::ok(json!({ "ok": true, "held_notes": notes }))
        }

        "sequencer_set" => {
            let target_id = args.get("node_id").and_then(|v| v.as_u64());
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let found = m.nodes.iter_mut().find(|n| {
                matches!(n.kind, NodeKind::StepSequencer { .. })
                    && target_id.map(|id| n.id == id).unwrap_or(true)
            });
            let Some(seq) = found else {
                return OpResponse::err(404, "No StepSequencer node in active module");
            };
            if let NodeKind::StepSequencer {
                bpm,
                playing,
                gate_ratio,
                step_count,
                steps_active,
                steps_note,
                ..
            } = &mut seq.kind
            {
                if steps_active.len() < crate::graph::MAX_SEQ_STEPS {
                    steps_active.resize(crate::graph::MAX_SEQ_STEPS, false);
                    steps_note.resize(crate::graph::MAX_SEQ_STEPS, 48);
                }
                if let Some(v) = args.get("bpm").and_then(|v| v.as_f64()) {
                    *bpm = v.clamp(40.0, 240.0);
                }
                if let Some(sc) = args.get("step_count").and_then(|v| v.as_u64()) {
                    *step_count = (sc as usize).clamp(1, crate::graph::MAX_SEQ_STEPS);
                }
                if let Some(p) = args.get("playing").and_then(|v| v.as_bool()) {
                    *playing = p;
                }
                if let Some(g) = args.get("gate_ratio").and_then(|v| v.as_f64()) {
                    *gate_ratio = g.clamp(0.1, 0.95);
                }
                if let Some(steps) = args.get("steps").and_then(|v| v.as_array()) {
                    if args.get("step_count").is_none() && steps.len() > 16 {
                        *step_count = if steps.len() > 32 { 64 } else { 32 };
                    }
                    for (i, item) in steps.iter().take(crate::graph::MAX_SEQ_STEPS).enumerate() {
                        if let Some(s) = item.as_str() {
                            if let Some(midi) = parse_note_name(s) {
                                steps_active[i] = true;
                                steps_note[i] = midi;
                            } else {
                                steps_active[i] = false;
                            }
                        } else if let Some(n) = item.as_u64() {
                            steps_active[i] = true;
                            steps_note[i] = (n as u8).min(127);
                        }
                    }
                }
                *ctx.status_msg = format!(
                    "AI updated {}-Step Sequencer ({:.0} BPM, {})",
                    *step_count,
                    *bpm,
                    if *playing { "PLAYING" } else { "STOPPED" }
                );
                return OpResponse::ok(json!({
                    "ok": true,
                    "bpm": *bpm,
                    "step_count": *step_count,
                    "playing": *playing,
                    "steps_active": &steps_active[..*step_count],
                    "steps_note": &steps_note[..*step_count]
                }));
            }
            OpResponse::err(500, "Unexpected node kind")
        }

        "sequencer_save" => {
            let Some(p) = args.get("path").and_then(|v| v.as_str()) else {
                return OpResponse::err(400, "path is required");
            };
            let target_id = args.get("node_id").and_then(|v| v.as_u64());
            let m = ctx
                .schematic
                .module_at(ctx.nav_path)
                .unwrap_or(&ctx.schematic.root);
            let Some(seq) = m.nodes.iter().find(|n| {
                matches!(n.kind, NodeKind::StepSequencer { .. })
                    && target_id.map(|id| n.id == id).unwrap_or(true)
            }) else {
                return OpResponse::err(404, "No StepSequencer node in active module");
            };
            if let NodeKind::StepSequencer {
                bpm,
                step_count,
                gate_ratio,
                steps_active,
                steps_note,
                steps_accent,
                ..
            } = &seq.kind
            {
                let pat = crate::graph::SeqPatternFile {
                    bpm: *bpm,
                    step_count: *step_count,
                    gate_ratio: *gate_ratio,
                    steps_active: steps_active.clone(),
                    steps_note: steps_note.clone(),
                    steps_accent: steps_accent.clone(),
                };
                let path = PathBuf::from(p);
                match pat.save_to_file(&path) {
                    Ok(()) => {
                        *ctx.status_msg = format!("Saved sequencer pattern: {}", path.display());
                        OpResponse::ok(json!({ "ok": true, "path": path.display().to_string(), "step_count": *step_count, "bpm": *bpm }))
                    }
                    Err(e) => OpResponse::err(400, e),
                }
            } else {
                OpResponse::err(500, "Unexpected node")
            }
        }

        "sequencer_load" => {
            let Some(p) = args.get("path").and_then(|v| v.as_str()) else {
                return OpResponse::err(400, "path is required");
            };
            let path = PathBuf::from(p);
            let pat = match crate::graph::SeqPatternFile::load_from_file(&path) {
                Ok(v) => v,
                Err(e) => return OpResponse::err(400, e),
            };
            let target_id = args.get("node_id").and_then(|v| v.as_u64());
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let Some(seq) = m.nodes.iter_mut().find(|n| {
                matches!(n.kind, NodeKind::StepSequencer { .. })
                    && target_id.map(|id| n.id == id).unwrap_or(true)
            }) else {
                return OpResponse::err(404, "No StepSequencer node in active module");
            };
            if let NodeKind::StepSequencer {
                bpm,
                step_count,
                gate_ratio,
                steps_active,
                steps_note,
                steps_accent,
                current_step,
                ..
            } = &mut seq.kind
            {
                *bpm = pat.bpm;
                *step_count = pat.step_count;
                *gate_ratio = pat.gate_ratio;
                *steps_active = pat.steps_active;
                *steps_note = pat.steps_note;
                *steps_accent = pat.steps_accent;
                *current_step = 0;
                *ctx.status_msg = format!("Loaded sequencer pattern: {}", path.display());
                OpResponse::ok(json!({ "ok": true, "path": path.display().to_string(), "step_count": *step_count, "bpm": *bpm }))
            } else {
                OpResponse::err(500, "Unexpected node")
            }
        }

        "music_generate_sequence" => {
            let root_str = args.get("root").and_then(|v| v.as_str()).unwrap_or("C3");
            let root = parse_note_name(root_str).unwrap_or(48);
            let scale_name = args.get("scale").and_then(|v| v.as_str()).unwrap_or("minor");
            let style = args.get("style").and_then(|v| v.as_str()).unwrap_or("acid");
            let bpm_val = args.get("bpm").and_then(|v| v.as_f64()).unwrap_or(126.0);
            let play = args.get("play").and_then(|v| v.as_bool()).unwrap_or(true);

            let intervals: &[u8] = match scale_name {
                "major" => &[0, 2, 4, 5, 7, 9, 11, 12],
                "dorian" => &[0, 2, 3, 5, 7, 9, 10, 12],
                "phrygian" => &[0, 1, 3, 5, 7, 8, 10, 12],
                "pentatonic" => &[0, 3, 5, 7, 10, 12, 15, 17],
                "blues" => &[0, 3, 5, 6, 7, 10, 12, 15],
                _ => &[0, 2, 3, 5, 7, 8, 10, 12], // natural minor
            };
            let pattern: &[Option<usize>] = match style {
                "arp" => &[
                    Some(0), Some(2), Some(4), Some(7), Some(4), Some(2), Some(0), Some(4),
                    Some(0), Some(2), Some(5), Some(7), Some(5), Some(4), Some(2), Some(4),
                ],
                "bassline" => &[
                    Some(0), None, Some(0), Some(0), None, Some(3), None, Some(4),
                    Some(0), None, Some(0), Some(2), None, Some(4), Some(3), None,
                ],
                "techno" => &[
                    Some(0), Some(0), None, Some(0), Some(7), None, Some(0), Some(2),
                    Some(0), Some(0), None, Some(5), Some(4), None, Some(2), Some(0),
                ],
                "ambient" => &[
                    Some(0), None, None, None, Some(4), None, None, None,
                    Some(7), None, None, None, Some(5), None, None, None,
                ],
                _ => &[
                    // acid
                    Some(0), None, Some(7), Some(2), None, Some(4), Some(0), Some(6),
                    Some(0), None, Some(4), None, Some(7), Some(6), Some(4), Some(2),
                ],
            };

            let mut steps_active = vec![false; crate::graph::MAX_SEQ_STEPS];
            let mut steps_note = vec![root; crate::graph::MAX_SEQ_STEPS];
            let req_len = args
                .get("step_count")
                .and_then(|v| v.as_u64())
                .map(|v| (v as usize).clamp(16, crate::graph::MAX_SEQ_STEPS))
                .unwrap_or(64);
            // 4-bar chord root offsets (Bar 1: I, Bar 2: I+var, Bar 3: VI/IV, Bar 4: V/turnaround)
            let bar_shifts: [i8; 4] = [0, 0, -4, -2];
            for bar in 0..4 {
                let shift = bar_shifts[bar];
                for (i, deg) in pattern.iter().enumerate() {
                    let idx = bar * 16 + i;
                    if let Some(d) = deg {
                        let d_var = if bar == 3 && i >= 12 { (*d + 2) % intervals.len() } else { *d % intervals.len() };
                        steps_active[idx] = true;
                        let n = (root as i16 + intervals[d_var] as i16 + shift as i16).clamp(24, 108) as u8;
                        steps_note[idx] = n;
                    }
                }
            }

            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let Some(seq) = m
                .nodes
                .iter_mut()
                .find(|n| matches!(n.kind, NodeKind::StepSequencer { .. }))
            else {
                return OpResponse::err(404, "No StepSequencer node in active module");
            };
            if let NodeKind::StepSequencer {
                bpm,
                playing,
                step_count,
                steps_active: sa,
                steps_note: sn,
                ..
            } = &mut seq.kind
            {
                *bpm = bpm_val.clamp(40.0, 240.0);
                *playing = play;
                *step_count = req_len;
                *sa = steps_active.clone();
                *sn = steps_note.clone();
            }
            *ctx.status_msg = format!(
                "AI composed {}-step {} {} {} progression ({:.0} BPM)",
                req_len, root_str, scale_name, style, bpm_val
            );
            OpResponse::ok(json!({
                "ok": true,
                "root": root_str,
                "scale": scale_name,
                "style": style,
                "bpm": bpm_val,
                "step_count": req_len,
                "playing": play,
                "steps_note": &steps_note[..req_len],
                "steps_active": &steps_active[..req_len]
            }))
        }

        "preset_list" => {
            let m = ctx
                .schematic
                .module_at(ctx.nav_path)
                .unwrap_or(&ctx.schematic.root);
            let found = m.nodes.iter().find_map(|n| match &n.kind {
                NodeKind::PresetManager { presets, current } => Some((presets, *current)),
                _ => None,
            });
            let Some((presets, current)) = found else {
                return OpResponse::ok(json!({ "current": null, "presets": [] }));
            };
            let names: Vec<JsonValue> = presets
                .iter()
                .enumerate()
                .map(|(i, p)| json!({"index": i, "name": p.name, "param_count": p.params.len()}))
                .collect();
            OpResponse::ok(json!({ "current": current, "presets": names }))
        }

        "preset_select" => {
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let name_arg = args.get("name").and_then(|v| v.as_str());
            let idx_arg = args.get("index").and_then(|v| v.as_u64()).map(|v| v as usize);

            let chosen = {
                let Some(pm) = m
                    .nodes
                    .iter_mut()
                    .find(|n| matches!(n.kind, NodeKind::PresetManager { .. }))
                else {
                    return OpResponse::err(404, "No PresetManager node in active module");
                };
                if let NodeKind::PresetManager { presets, current } = &mut pm.kind {
                    let target = if let Some(idx) = idx_arg {
                        (idx < presets.len()).then_some(idx)
                    } else if let Some(name) = name_arg {
                        let q = name.to_ascii_lowercase();
                        presets
                            .iter()
                            .position(|p| p.name.to_ascii_lowercase().contains(&q))
                    } else {
                        None
                    };
                    let Some(idx) = target else {
                        return OpResponse::err(404, "Preset not found");
                    };
                    *current = idx;
                    presets[idx].clone()
                } else {
                    return OpResponse::err(500, "Unexpected node");
                }
            };
            m.apply_preset(&chosen);
            evaluate_schematic(ctx.schematic, 0.016);
            *ctx.status_msg = format!("AI recalled preset: {}", chosen.name);
            OpResponse::ok(json!({ "ok": true, "preset": chosen.name }))
        }

        "preset_save" => {
            let Some(name) = args.get("name").and_then(|v| v.as_str()) else {
                return OpResponse::err(400, "name is required");
            };
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let snap = m.capture_preset(name);
            let Some(pm) = m
                .nodes
                .iter_mut()
                .find(|n| matches!(n.kind, NodeKind::PresetManager { .. }))
            else {
                return OpResponse::err(404, "No PresetManager node in active module");
            };
            if let NodeKind::PresetManager { presets, current } = &mut pm.kind {
                if let Some(pos) = presets
                    .iter()
                    .position(|p| p.name.eq_ignore_ascii_case(name))
                {
                    presets[pos] = snap;
                    *current = pos;
                } else {
                    presets.push(snap);
                    *current = presets.len() - 1;
                }
            }
            *ctx.status_msg = format!("AI saved preset: {}", name);
            OpResponse::ok(json!({ "ok": true, "saved": name }))
        }

        "audio_status" => {
            let (peak_l, peak_r) = ctx
                .audio
                .peaks
                .values()
                .copied()
                .fold((0.0f32, 0.0f32), |(al, ar), (l, r)| (al.max(l), ar.max(r)));
            let spectrum = ctx
                .audio
                .spectra
                .values()
                .next()
                .cloned()
                .unwrap_or_default();
            let avg_slice = |s: &[f32]| -> f32 {
                if s.is_empty() {
                    0.0
                } else {
                    s.iter().sum::<f32>() / s.len() as f32
                }
            };
            let n = spectrum.len();
            let bass = if n >= 8 { avg_slice(&spectrum[0..8]) } else { 0.0 };
            let mid = if n >= 24 { avg_slice(&spectrum[8..24]) } else { 0.0 };
            let high = if n > 24 { avg_slice(&spectrum[24..n]) } else { 0.0 };

            let m = ctx
                .schematic
                .module_at(ctx.nav_path)
                .unwrap_or(&ctx.schematic.root);
            let seq_step = m.nodes.iter().find_map(|nd| match &nd.kind {
                NodeKind::StepSequencer { current_step, .. } => Some(*current_step),
                _ => None,
            });
            let held_notes: Vec<u8> = m
                .nodes
                .iter()
                .find_map(|nd| match &nd.kind {
                    NodeKind::MidiKeyboard { held_notes, .. } => Some(held_notes.clone()),
                    _ => None,
                })
                .unwrap_or_default();

            OpResponse::ok(json!({
                "device": ctx.audio.device_name,
                "input_device": ctx.audio.input_device_name,
                "sample_rate": ctx.audio.sample_rate,
                "active": ctx.audio.active,
                "input_active": ctx.audio.input_active,
                "peak_l": peak_l,
                "peak_r": peak_r,
                "bands": { "bass": bass, "mid": mid, "high": high },
                "spectrum": spectrum,
                "peaks": ctx.audio.peaks,
                "active_voices": ctx.audio.active_voices,
                "sequencer_step": seq_step,
                "held_notes": held_notes,
                "recording": ctx.audio.recording,
                "playing_back": ctx.audio.playing_back,
                "recorded_secs": ctx.audio.recorded_secs,
                "playback_secs": ctx.audio.playback_secs,
            }))
        }

        "audio_mute" => {
            let muted_val = args.get("muted").and_then(|v| v.as_bool()).unwrap_or(true);
            if let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) {
                for n in &mut m.nodes {
                    if let NodeKind::AudioOut { muted, .. } = &mut n.kind {
                        *muted = muted_val;
                    }
                }
            }
            OpResponse::ok(json!({ "ok": true, "muted": muted_val }))
        }

        "midi_note_on" => {
            let note = match args.get("note") {
                Some(v) if v.is_u64() => Some((v.as_u64().unwrap() as u8).min(127)),
                Some(v) if v.is_string() => parse_note_name(v.as_str().unwrap()),
                _ => None,
            };
            let Some(note) = note else {
                return OpResponse::err(400, "Valid note (0..127 or 'C4') is required");
            };
            let target_id = args.get("node_id").and_then(|v| v.as_u64());
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let Some(kbd) = m.nodes.iter_mut().find(|n| {
                matches!(n.kind, NodeKind::MidiKeyboard { .. })
                    && target_id.map(|id| n.id == id).unwrap_or(true)
            }) else {
                return OpResponse::err(404, "No MidiKeyboard node in active module");
            };
            if let NodeKind::MidiKeyboard {
                held_notes,
                last_note,
                ..
            } = &mut kbd.kind
            {
                if !held_notes.contains(&note) {
                    held_notes.push(note);
                }
                *last_note = Some(note);
                return OpResponse::ok(json!({ "ok": true, "note": note, "held_notes": held_notes }));
            }
            OpResponse::err(500, "Unexpected node")
        }

        "midi_note_off" => {
            let note = match args.get("note") {
                Some(v) if v.is_u64() => Some((v.as_u64().unwrap() as u8).min(127)),
                Some(v) if v.is_string() => parse_note_name(v.as_str().unwrap()),
                _ => None,
            };
            let Some(note) = note else {
                return OpResponse::err(400, "Valid note (0..127 or 'C4') is required");
            };
            let target_id = args.get("node_id").and_then(|v| v.as_u64());
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let Some(kbd) = m.nodes.iter_mut().find(|n| {
                matches!(n.kind, NodeKind::MidiKeyboard { .. })
                    && target_id.map(|id| n.id == id).unwrap_or(true)
            }) else {
                return OpResponse::err(404, "No MidiKeyboard node in active module");
            };
            if let NodeKind::MidiKeyboard { held_notes, .. } = &mut kbd.kind {
                held_notes.retain(|&n| n != note);
                return OpResponse::ok(json!({ "ok": true, "note": note, "held_notes": held_notes }));
            }
            OpResponse::err(500, "Unexpected node")
        }

        "midi_panic" => {
            let stop_seq = args
                .get("stop_sequencer")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) {
                for n in &mut m.nodes {
                    match &mut n.kind {
                        NodeKind::MidiKeyboard { held_notes, .. } => held_notes.clear(),
                        NodeKind::StepSequencer { playing, .. } if stop_seq => *playing = false,
                        _ => {}
                    }
                }
            }
            *ctx.status_msg = "MIDI Panic — All Notes Off.".into();
            OpResponse::ok(json!({ "ok": true, "all_notes_off": true }))
        }

        "midi_cc" => {
            let Some(raw_val) = args.get("value").and_then(|v| v.as_f64()) else {
                return OpResponse::err(400, "value is required");
            };
            let normalized = args
                .get("normalized")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let norm = if normalized {
                raw_val.clamp(0.0, 1.0)
            } else {
                (raw_val / 127.0).clamp(0.0, 1.0)
            };
            let cc = args.get("cc").and_then(|v| v.as_u64());
            let target_lbl = args.get("target").and_then(|v| v.as_str()).map(|s| s.to_ascii_lowercase());
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };

            // 1. Explicit target knob/slider by label
            if let Some(q) = &target_lbl {
                for n in &mut m.nodes {
                    if n.label.to_ascii_lowercase().contains(q) {
                        match &mut n.kind {
                            NodeKind::Knob { value, min, max, .. }
                            | NodeKind::Slider { value, min, max } => {
                                *value = *min + (*max - *min) * norm;
                                let lbl = n.label.clone();
                                let v = *value;
                                evaluate_schematic(ctx.schematic, 0.016);
                                return OpResponse::ok(json!({ "ok": true, "target": lbl, "value": v }));
                            }
                            _ => {}
                        }
                    }
                }
            }

            // 2. Standard MIDI CC mapping across synth controls
            let cc_num = cc.unwrap_or(74);
            let mut applied = String::new();
            for n in &mut m.nodes {
                let lbl = n.label.to_ascii_lowercase();
                match cc_num {
                    74 => {
                        // Filter Cutoff
                        if let NodeKind::Knob { value, min, max, .. } = &mut n.kind {
                            if lbl.contains("cutoff") {
                                *value = *min + (*max - *min) * norm;
                                applied = format!("{}={:.1}", n.label, *value);
                                break;
                            }
                        } else if let NodeKind::PolyFilter { cutoff_hz, .. }
                        | NodeKind::AudioFilter { cutoff_hz, .. } = &mut n.kind
                        {
                            *cutoff_hz = 80.0 + norm * 11_920.0;
                            applied = format!("cutoff={:.0}Hz", *cutoff_hz);
                        }
                    }
                    71 => {
                        // Filter Resonance
                        if let NodeKind::Knob { value, min, max, .. } = &mut n.kind {
                            if lbl.contains("reso") {
                                *value = *min + (*max - *min) * norm;
                                applied = format!("{}={:.2}", n.label, *value);
                                break;
                            }
                        } else if let NodeKind::PolyFilter { resonance, .. }
                        | NodeKind::AudioFilter { resonance, .. } = &mut n.kind
                        {
                            *resonance = norm * 0.92;
                            applied = format!("resonance={:.2}", *resonance);
                        }
                    }
                    73 => {
                        if let NodeKind::PolyAdsr { attack_ms, .. } = &mut n.kind {
                            *attack_ms = 2.0 + norm * 1200.0;
                            applied = format!("attack={:.0}ms", *attack_ms);
                        }
                    }
                    72 => {
                        if let NodeKind::PolyAdsr { release_ms, .. } = &mut n.kind {
                            *release_ms = 20.0 + norm * 2500.0;
                            applied = format!("release={:.0}ms", *release_ms);
                        }
                    }
                    91 => {
                        if let NodeKind::Knob { value, min, max, .. } = &mut n.kind {
                            if lbl.contains("reverb") {
                                *value = *min + (*max - *min) * norm;
                                applied = format!("{}={:.2}", n.label, *value);
                                break;
                            }
                        } else if let NodeKind::AudioReverb { mix, .. } = &mut n.kind {
                            *mix = norm;
                            applied = format!("reverb_mix={:.2}", *mix);
                        }
                    }
                    93 => {
                        if let NodeKind::AudioChorus { mix, .. } = &mut n.kind {
                            *mix = norm;
                            applied = format!("chorus_mix={:.2}", *mix);
                        }
                    }
                    94 => {
                        if let NodeKind::Knob { value, min, max, .. } = &mut n.kind {
                            if lbl.contains("drive") {
                                *value = *min + (*max - *min) * norm;
                                applied = format!("{}={:.2}", n.label, *value);
                                break;
                            }
                        } else if let NodeKind::AudioDrive { drive, .. } = &mut n.kind {
                            *drive = 1.0 + norm * 15.0;
                            applied = format!("drive={:.2}", *drive);
                        }
                    }
                    7 => {
                        if let NodeKind::AudioOut { gain, .. } = &mut n.kind {
                            *gain = norm * 1.2;
                            applied = format!("master_gain={:.2}", *gain);
                        }
                    }
                    _ => {}
                }
            }
            if applied.is_empty() {
                return OpResponse::err(404, format!("No mapped control found for CC {}", cc_num));
            }
            evaluate_schematic(ctx.schematic, 0.016);
            OpResponse::ok(json!({ "ok": true, "cc": cc_num, "norm": norm, "applied": applied }))
        }

        "sequencer_trigger_step" => {
            let Some(step_u64) = args.get("step").and_then(|v| v.as_u64()) else {
                return OpResponse::err(400, "step (0..63) is required");
            };
            let trigger = args.get("trigger").and_then(|v| v.as_bool()).unwrap_or(true);
            let Some(m) = ctx.schematic.module_at_mut(ctx.nav_path) else {
                return OpResponse::err(500, "Active module unavailable");
            };
            let mut trig_note: Option<u8> = None;
            let mut found = false;
            let mut resolved_step = 0usize;
            for n in &mut m.nodes {
                if let NodeKind::StepSequencer {
                    step_count,
                    steps_active,
                    steps_note,
                    current_step,
                    ..
                } = &mut n.kind
                {
                    found = true;
                    let len = (*step_count).clamp(1, steps_active.len().min(steps_note.len()).max(1));
                    let step = (step_u64 as usize) % len;
                    resolved_step = step;
                    if let Some(v) = args.get("note") {
                        if let Some(num) = v.as_u64() {
                            steps_note[step] = (num as u8).min(127);
                        } else if let Some(s) = v.as_str() {
                            if let Some(midi) = parse_note_name(s) {
                                steps_note[step] = midi;
                                steps_active[step] = true;
                            } else {
                                steps_active[step] = false;
                            }
                        }
                    }
                    if let Some(act) = args.get("active").and_then(|v| v.as_bool()) {
                        steps_active[step] = act;
                    }
                    if trigger {
                        *current_step = step;
                        if steps_active[step] {
                            trig_note = Some(steps_note[step]);
                        }
                    }
                    break;
                }
            }
            if !found {
                return OpResponse::err(404, "No StepSequencer node in active module");
            }
            if trigger {
                for n in &mut m.nodes {
                    if let NodeKind::MidiKeyboard {
                        held_notes,
                        last_note,
                        ..
                    } = &mut n.kind
                    {
                        held_notes.clear();
                        if let Some(note) = trig_note {
                            held_notes.push(note);
                            *last_note = Some(note);
                        }
                        break;
                    }
                }
            }
            OpResponse::ok(json!({ "ok": true, "step": resolved_step, "note": trig_note }))
        }

        "record_start" => {
            ctx.audio_engine.start_recording();
            *ctx.status_msg = "Recording live stereo audio...".into();
            OpResponse::ok(json!({ "ok": true, "recording": true }))
        }

        "record_stop" => {
            let secs = ctx.audio_engine.stop_recording();
            ctx.audio_engine.stop_playback();
            *ctx.status_msg = format!("Recorder stopped ({:.2} s captured).", secs);
            OpResponse::ok(json!({ "ok": true, "recording": false, "recorded_secs": secs }))
        }

        "record_play" => match ctx.audio_engine.start_playback() {
            Ok(secs) => {
                *ctx.status_msg = format!("Playing back {:.2} s audio...", secs);
                OpResponse::ok(json!({ "ok": true, "playing_back": true, "duration_secs": secs }))
            }
            Err(e) => OpResponse::err(400, e),
        },

        "record_save" => {
            let Some(p) = args.get("path").and_then(|v| v.as_str()) else {
                return OpResponse::err(400, "path is required");
            };
            let path = PathBuf::from(p);
            match ctx.audio_engine.save_wav(&path) {
                Ok((frames, sr, secs)) => {
                    *ctx.status_msg = format!("Saved WAV ({:.2} s): {}", secs, path.display());
                    OpResponse::ok(json!({
                        "ok": true,
                        "path": path.display().to_string(),
                        "frames": frames,
                        "sample_rate": sr,
                        "seconds": secs
                    }))
                }
                Err(e) => OpResponse::err(400, e),
            }
        }

        "record_load" => {
            let Some(p) = args.get("path").and_then(|v| v.as_str()) else {
                return OpResponse::err(400, "path is required");
            };
            let auto_play = args.get("play").and_then(|v| v.as_bool()).unwrap_or(false);
            let path = PathBuf::from(p);
            match ctx.audio_engine.load_wav(&path) {
                Ok((frames, sr, secs)) => {
                    if auto_play {
                        let _ = ctx.audio_engine.start_playback();
                    }
                    *ctx.status_msg = format!("Loaded WAV ({:.2} s): {}", secs, path.display());
                    OpResponse::ok(json!({
                        "ok": true,
                        "path": path.display().to_string(),
                        "frames": frames,
                        "sample_rate": sr,
                        "seconds": secs,
                        "playing_back": auto_play
                    }))
                }
                Err(e) => OpResponse::err(400, e),
            }
        }

        "record_bounce" => {
            let Some(p) = args.get("path").and_then(|v| v.as_str()) else {
                return OpResponse::err(400, "path is required");
            };
            let secs = args.get("seconds").and_then(|v| v.as_f64()).unwrap_or(4.0) as f32;
            let path = PathBuf::from(p);
            match ctx.audio_engine.render_to_wav(ctx.schematic, secs, &path) {
                Ok((frames, sr, actual_secs)) => {
                    *ctx.status_msg = format!(
                        "Bounced {:.2} s stereo WAV: {}",
                        actual_secs,
                        path.display()
                    );
                    OpResponse::ok(json!({
                        "ok": true,
                        "path": path.display().to_string(),
                        "frames": frames,
                        "sample_rate": sr,
                        "seconds": actual_secs
                    }))
                }
                Err(e) => OpResponse::err(400, e),
            }
        }

        "export_standalone" => {
            let Some(p) = args.get("path").and_then(|v| v.as_str()) else {
                return OpResponse::err(400, "path is required");
            };
            let Some(runner_bin) = locate_runner_template() else {
                return OpResponse::err(400, "Runner template binary not found — run `cargo build --workspace` first");
            };
            let dest = PathBuf::from(p);
            if let Some(parent) = dest.parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
            match crate::graph::export_standalone_bundle(ctx.schematic, &runner_bin, &dest) {
                Ok(()) => {
                    *ctx.status_msg = format!("Exported standalone app: {}", dest.display());
                    OpResponse::ok(json!({ "ok": true, "format": "standalone", "path": dest.display().to_string() }))
                }
                Err(e) => OpResponse::err(400, e),
            }
        }

        "export_clap" => {
            let Some(p) = args.get("path").and_then(|v| v.as_str()) else {
                return OpResponse::err(400, "path is required");
            };
            let Some(lib_path) = locate_plugin_template() else {
                return OpResponse::err(400, "Plugin template library not found — run `cargo build --workspace` first");
            };
            let dest = PathBuf::from(p);
            match crate::graph::export_clap_plugin(ctx.schematic, &lib_path, &dest) {
                Ok(()) => {
                    *ctx.status_msg = format!("Exported CLAP plugin: {}", dest.display());
                    OpResponse::ok(json!({ "ok": true, "format": "clap", "path": dest.display().to_string() }))
                }
                Err(e) => OpResponse::err(400, e),
            }
        }

        "export_vst3" => {
            let Some(p) = args.get("path").and_then(|v| v.as_str()) else {
                return OpResponse::err(400, "path is required");
            };
            let Some(lib_path) = locate_plugin_template() else {
                return OpResponse::err(400, "Plugin template library not found — run `cargo build --workspace` first");
            };
            let dest = PathBuf::from(p);
            match crate::graph::export_vst3_bundle(ctx.schematic, &lib_path, &dest) {
                Ok(bin_path) => {
                    *ctx.status_msg = format!("Exported VST3 bundle: {}", dest.display());
                    OpResponse::ok(json!({
                        "ok": true,
                        "format": "vst3",
                        "bundle": dest.display().to_string(),
                        "binary": bin_path.display().to_string()
                    }))
                }
                Err(e) => OpResponse::err(400, e),
            }
        }

        "rt_sync_status" => {
            let st = ctx.audio_engine.rt_sync_status();
            OpResponse::ok(json!({
                "status": st,
                "shm_layout": {
                    "magic": "FFSHM001 (offset 0, 8 bytes)",
                    "version": "u32 (offset 8)",
                    "telemetry_seq": "AtomicU32 (offset 12)",
                    "sample_rate": "u32 (offset 16)",
                    "active_voices": "u32 (offset 20)",
                    "peak_l": "f32 (offset 24)",
                    "peak_r": "f32 (offset 28)",
                    "bass": "f32 (offset 32)",
                    "mid": "f32 (offset 36)",
                    "high": "f32 (offset 40)",
                    "sequencer_step": "u32 (offset 44)",
                    "spectrum_48": "[f32; 48] (offset 48..240)",
                    "cmd_write_idx": "AtomicU32 (offset 240)",
                    "cmd_read_idx": "AtomicU32 (offset 244)",
                    "cmd_ring_256x4": "[[u8; 4]; 256] (offset 248..1272)"
                },
                "udp_wire": "Send raw 3-byte MIDI (0x90 note vel, 0x80 note 0, 0xB0 cc val) OR JSON {\"op\":\"note_on\",\"note\":60}"
            }))
        }

        "rt_sync_telemetry_target" => {
            let target = args
                .get("target")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| !s.is_empty());
            match target {
                None => {
                    ctx.audio_engine.set_rt_telemetry_target(None);
                    OpResponse::ok(json!({ "ok": true, "telemetry_target": null }))
                }
                Some(addr_str) => match addr_str.parse::<std::net::SocketAddr>() {
                    Ok(addr) => {
                        ctx.audio_engine.set_rt_telemetry_target(Some(addr));
                        OpResponse::ok(json!({ "ok": true, "telemetry_target": addr.to_string() }))
                    }
                    Err(e) => OpResponse::err(400, format!("Invalid socket address '{}': {}", addr_str, e)),
                },
            }
        }

        _ => OpResponse::err(404, format!("Unknown operation '{}'", tool)),
    }
}

/// Handle one **MCP (Model Context Protocol) JSON-RPC 2.0** request (`initialize`, `tools/list`, `tools/call`, `resources/list`, `resources/read`).
pub fn handle_mcp_jsonrpc(ctx: &mut LiveContext<'_>, req: &JsonValue) -> JsonValue {
    let id = req.get("id").cloned().unwrap_or(JsonValue::Null);
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "subscribe": false, "listChanged": false }
                },
                "serverInfo": {
                    "name": APP_NAME.to_ascii_lowercase(),
                    "version": APP_VERSION
                }
            }
        }),
        "notifications/initialized" | "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => {
            let tools: Vec<JsonValue> = operation_registry()
                .into_iter()
                .map(|op| {
                    json!({
                        "name": op.tool_name,
                        "description": format!("{} — {}", op.summary, op.description),
                        "inputSchema": op.input_schema
                    })
                })
                .collect();
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": tools }
            })
        }
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let resp = execute_operation(ctx, name, &args);
            let text = serde_json::to_string_pretty(&resp.body).unwrap_or_default();
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": text }],
                    "isError": resp.status >= 400
                }
            })
        }
        "resources/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "resources": [
                    {
                        "uri": "studio://dictionary",
                        "name": "Function & Component Dictionary",
                        "description": "Complete catalog of components, pins, DSP Code functions, Lua draw(v) API, and music helpers",
                        "mimeType": "application/json"
                    },
                    {
                        "uri": "studio://schematic",
                        "name": "Active Live Schematic",
                        "description": "Full JSON of the currently running schematic",
                        "mimeType": "application/json"
                    }
                ]
            }
        }),
        "resources/read" => {
            let uri = params.get("uri").and_then(|v| v.as_str()).unwrap_or("");
            let text = match uri {
                "studio://dictionary" => {
                    serde_json::to_string_pretty(&build_function_dictionary()).unwrap_or_default()
                }
                "studio://schematic" => ctx.schematic.to_json_pretty().unwrap_or_default(),
                _ => {
                    return json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": format!("Unknown resource '{}'", uri) }
                    });
                }
            };
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "contents": [{ "uri": uri, "mimeType": "application/json", "text": text }]
                }
            })
        }
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {}", method) }
        }),
    }
}

fn locate_runner_template() -> Option<PathBuf> {
    let bin_name = if cfg!(target_os = "windows") {
        "ff-runner.exe"
    } else {
        "ff-runner"
    };
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let p = exe_dir.join(bin_name);
    p.exists().then_some(p)
}

fn locate_plugin_template() -> Option<PathBuf> {
    let lib_name = if cfg!(target_os = "windows") {
        "ff_plugin.dll"
    } else if cfg!(target_os = "macos") {
        "libff_plugin.dylib"
    } else {
        "libff_plugin.so"
    };
    let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let p = exe_dir.join(lib_name);
    if p.exists() {
        return Some(p);
    }
    None
}

fn resolve_node_id(m: &crate::graph::Module, args: &JsonValue) -> Option<NodeId> {
    if let Some(id) = args.get("id").and_then(|v| v.as_u64()) {
        if m.node(id).is_some() {
            return Some(id);
        }
    }
    if let Some(lbl) = args.get("label").and_then(|v| v.as_str()) {
        let q = lbl.to_ascii_lowercase();
        if let Some(n) = m.nodes.iter().find(|n| n.label.to_ascii_lowercase() == q) {
            return Some(n.id);
        }
        if let Some(n) = m
            .nodes
            .iter()
            .find(|n| n.label.to_ascii_lowercase().contains(&q))
        {
            return Some(n.id);
        }
    }
    None
}

fn parse_wave(args: &JsonValue) -> Option<OscWave> {
    match args.get("waveform").and_then(|v| v.as_str())?.to_ascii_lowercase().as_str() {
        "sine" => Some(OscWave::Sine),
        "saw" => Some(OscWave::Saw),
        "square" => Some(OscWave::Square),
        "tri" | "triangle" => Some(OscWave::Triangle),
        _ => None,
    }
}

fn parse_filter(args: &JsonValue) -> Option<FilterMode> {
    match args.get("filter_mode").and_then(|v| v.as_str())?.to_ascii_lowercase().as_str() {
        "lp" | "lowpass" => Some(FilterMode::LowPass),
        "bp" | "bandpass" => Some(FilterMode::BandPass),
        "hp" | "highpass" => Some(FilterMode::HighPass),
        _ => None,
    }
}

fn parse_drive(args: &JsonValue) -> Option<DriveMode> {
    match args.get("drive_mode").and_then(|v| v.as_str())?.to_ascii_lowercase().as_str() {
        "soft" => Some(DriveMode::Soft),
        "tube" => Some(DriveMode::Tube),
        "hard" => Some(DriveMode::Hard),
        "fold" => Some(DriveMode::Fold),
        _ => None,
    }
}

fn parse_arp(args: &JsonValue) -> Option<ArpMode> {
    match args.get("arp_mode").and_then(|v| v.as_str())?.to_ascii_lowercase().as_str() {
        "up" => Some(ArpMode::Up),
        "down" => Some(ArpMode::Down),
        "up/dn" | "updown" => Some(ArpMode::UpDown),
        "rand" | "random" => Some(ArpMode::Random),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_tools_list_and_music_composition_flow() {
        let mut sc = starter_workstation_demo();
        let mut nav = Vec::new();
        let audio = AudioTelemetry::default();
        let mut engine = AudioEngine::start();
        let mut fp = false;
        let mut fit = false;
        let mut status = String::new();
        let mut ctx = LiveContext {
            schematic: &mut sc,
            nav_path: &mut nav,
            audio: &audio,
            audio_engine: &mut engine,
            is_front_panel: &mut fp,
            pending_fit_view: &mut fit,
            status_msg: &mut status,
        };

        // 1. Verify MCP tools/list exposes all operations
        let list_resp = handle_mcp_jsonrpc(&mut ctx, &json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}));
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert!(tools.len() >= 18, "Expected full AI toolset, got {}", tools.len());

        // 2. Compose a Phrygian acid sequence via MCP tools/call
        let gen_resp = handle_mcp_jsonrpc(
            &mut ctx,
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": {
                    "name": "music_generate_sequence",
                    "arguments": { "root": "F2", "scale": "phrygian", "style": "acid", "bpm": 132, "play": true }
                }
            }),
        );
        assert_eq!(gen_resp["result"]["isError"], false);

        // 3. Recall a preset wirelessly via MCP
        let preset_resp = handle_mcp_jsonrpc(
            &mut ctx,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "preset_select",
                    "arguments": { "name": "West-Coast Fold" }
                }
            }),
        );
        assert_eq!(preset_resp["result"]["isError"], false);

        // 4. Verify OpenAPI 3.1 spec covers every registered operation
        let spec = build_openapi_spec("http://127.0.0.1:7420");
        assert_eq!(spec["openapi"], "3.1.0");
        assert!(spec["paths"]["/api/music/generate"]["post"].is_object());
        assert!(spec["paths"]["/api/dictionary"]["get"].is_object());
    }
}
