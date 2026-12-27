use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::audio::{DriveMode, FilterMode, OscWave};
use crate::brand::BUNDLE_MAGIC;
use crate::types::{Category, PinType, Value};

pub type NodeId = u64;
pub type WireId = u64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinDef {
    pub name: String,
    pub ty: PinType,
}

impl PinDef {
    pub fn new(name: impl Into<String>, ty: PinType) -> Self {
        Self {
            name: name.into(),
            ty,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArpMode {
    Up,
    Down,
    UpDown,
    Random,
}

impl ArpMode {
    pub const ALL: &'static [ArpMode] = &[
        ArpMode::Up,
        ArpMode::Down,
        ArpMode::UpDown,
        ArpMode::Random,
    ];
    pub fn label(self) -> &'static str {
        match self {
            ArpMode::Up => "Up",
            ArpMode::Down => "Down",
            ArpMode::UpDown => "Up/Dn",
            ArpMode::Random => "Rand",
        }
    }
}

pub const MAX_SEQ_STEPS: usize = 64;

/// Standalone save/load file format for StepSequencer patterns (`.ffseq.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeqPatternFile {
    pub bpm: f64,
    #[serde(default = "default_seq_len")]
    pub step_count: usize,
    #[serde(default = "default_seq_gate")]
    pub gate_ratio: f64,
    pub steps_active: Vec<bool>,
    pub steps_note: Vec<u8>,
    #[serde(default)]
    pub steps_accent: Vec<bool>,
}

fn default_seq_gate() -> f64 {
    0.60
}

impl SeqPatternFile {
    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut p: Self = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let (len, act, nts, acc) = make_seq_buffers(p.step_count, &p.steps_active, &p.steps_note);
        p.step_count = len;
        p.steps_active = act;
        p.steps_note = nts;
        if p.steps_accent.len() < MAX_SEQ_STEPS {
            p.steps_accent = acc;
        }
        p.bpm = p.bpm.clamp(40.0, 240.0);
        p.gate_ratio = p.gate_ratio.clamp(0.1, 0.95);
        Ok(p)
    }
}

fn default_seq_len() -> usize {
    64
}

/// Build padded 64-step sequencer buffers from a repeating or explicit slice of steps.
pub fn make_seq_buffers(
    step_count: usize,
    active_src: &[bool],
    notes_src: &[u8],
) -> (usize, Vec<bool>, Vec<u8>, Vec<bool>) {
    let len = step_count.clamp(1, MAX_SEQ_STEPS);
    let mut active = vec![false; MAX_SEQ_STEPS];
    let mut notes = vec![48u8; MAX_SEQ_STEPS];
    let mut accent = vec![false; MAX_SEQ_STEPS];
    if !active_src.is_empty() {
        for i in 0..MAX_SEQ_STEPS {
            active[i] = active_src[i % active_src.len()];
        }
    }
    if !notes_src.is_empty() {
        for i in 0..MAX_SEQ_STEPS {
            notes[i] = notes_src[i % notes_src.len()];
        }
    }
    for i in (0..MAX_SEQ_STEPS).step_by(4) {
        accent[i] = active[i];
    }
    (len, active, notes, accent)
}

/// Wireless preset value snapshot (captured/applied by node label with zero wires).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PresetVal {
    Float(f64),
    Bool(bool),
    Wave(OscWave),
    Filter(FilterMode),
    Drive(DriveMode),
    Seq {
        bpm: f64,
        #[serde(default = "default_seq_len")]
        step_count: usize,
        active: Vec<bool>,
        notes: Vec<u8>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresetEntry {
    pub name: String,
    pub params: HashMap<String, PresetVal>,
}

/// All built-in node kinds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum NodeKind {
    // ── GUI (interactive on schematic + composable in Front Panel via P) ──
    Knob {
        value: f64,
        min: f64,
        max: f64,
        unit: String,
    },
    Slider {
        value: f64,
        min: f64,
        max: f64,
    },
    Toggle {
        state: bool,
    },
    Button {
        caption: String,
        #[serde(skip)]
        pulse_count: u64,
        #[serde(skip)]
        held: bool,
    },
    Led {
        color_on: String,
    },
    BarMeter {
        min: f64,
        max: f64,
        bipolar: bool,
    },
    EditBox {
        text: String,
    },
    Dropdown {
        options: Vec<String>,
        selected: usize,
    },
    Label {
        text: String,
        font_size: f32,
    },
    DisplayWindow {
        width: f32,
        height: f32,
    },

    // ── Maths ──
    Add,
    Sub,
    Mul,
    Div,
    Abs,
    Clamp {
        min: f64,
        max: f64,
    },
    MapRange {
        in_min: f64,
        in_max: f64,
        out_min: f64,
        out_max: f64,
    },
    Format {
        template: String,
    },

    // ── Flow & Live Probes ──
    WatchFloat,
    WatchInt,
    WatchString,
    WatchBool,
    TriggerCounter {
        count: i64,
        #[serde(skip)]
        last_trig: u64,
    },
    Pulser {
        interval_ms: f64,
        enabled: bool,
        #[serde(skip)]
        accum_ms: f64,
        #[serde(skip)]
        pulse_count: u64,
        #[serde(skip)]
        blink_ms: f64,
    },
    Selector,
    WirelessSend {
        channel: String,
    },
    WirelessRecv {
        channel: String,
    },

    // ── Inline Code Card (Lua 5.4) ──
    LuaCard {
        code: String,
        enabled: bool,
        in_count: usize,
        out_count: usize,
        has_view: bool,
        #[serde(skip)]
        last_error: Option<String>,
        #[serde(skip)]
        watches: Vec<(String, String)>,
    },

    // ── Hierarchy (Nested Modules) ──
    SubModule {
        module: Box<Module>,
    },
    ModuleIn {
        port_name: String,
        ty: PinType,
    },
    ModuleOut {
        port_name: String,
        ty: PinType,
    },

    // ── Audio / DSP (Blue real-time mono stream domain) ──
    AudioOsc {
        waveform: OscWave,
        freq: f64,
        gain: f64,
    },
    AudioLfo {
        waveform: OscWave,
        rate_hz: f64,
        depth: f64,
        offset: f64,
        #[serde(skip)]
        phase: f64,
    },
    AudioFilter {
        mode: FilterMode,
        cutoff_hz: f64,
        resonance: f64,
    },
    AudioGain {
        gain: f64,
    },
    AudioMixer,
    AudioDelay {
        delay_ms: f64,
        feedback: f64,
        mix: f64,
    },
    AudioScope,
    AudioSpectrum,
    AudioIn {
        gain: f64,
        enabled: bool,
    },
    AudioOut {
        gain: f64,
        muted: bool,
    },

    // ── MIDI (Red) & 8-Voice Polyphonic DSP (White) ──
    MidiKeyboard {
        octave: i32,
        pc_keys_enabled: bool,
        #[serde(skip)]
        held_notes: Vec<u8>,
        #[serde(skip)]
        last_note: Option<u8>,
    },
    PolyOsc {
        waveform: OscWave,
        semitones: f64,
        detune_cents: f64,
        gain: f64,
    },
    PolyFilter {
        mode: FilterMode,
        cutoff_hz: f64,
        resonance: f64,
        env_amt_hz: f64,
    },
    PolyAdsr {
        attack_ms: f64,
        decay_ms: f64,
        sustain: f64,
        release_ms: f64,
    },
    PolyCombiner {
        gain: f64,
    },
    StepSequencer {
        bpm: f64,
        playing: bool,
        gate_ratio: f64,
        #[serde(default = "default_seq_len")]
        step_count: usize,
        steps_active: Vec<bool>,
        steps_note: Vec<u8>,
        steps_accent: Vec<bool>,
        #[serde(skip)]
        view_page: usize,
        #[serde(skip)]
        current_step: usize,
        #[serde(skip)]
        accum_ms: f64,
        #[serde(skip)]
        step_trig_seq: u64,
        #[serde(skip)]
        held_notes: Vec<u8>,
    },
    MidiArp {
        mode: ArpMode,
        bpm: f64,
        rate_div: usize,
        octaves: usize,
        enabled: bool,
        #[serde(skip)]
        accum_ms: f64,
        #[serde(skip)]
        step_idx: usize,
        #[serde(skip)]
        held_notes: Vec<u8>,
    },
    AudioDrive {
        mode: DriveMode,
        drive: f64,
        mix: f64,
    },
    AudioChorus {
        rate_hz: f64,
        depth_ms: f64,
        mix: f64,
    },
    AudioReverb {
        room_size: f64,
        damping: f64,
        mix: f64,
    },
    DspCodeCard {
        code: String,
        enabled: bool,
        #[serde(skip)]
        last_error: Option<String>,
    },
    PresetManager {
        presets: Vec<PresetEntry>,
        current: usize,
    },

    // ── Hardware & Network I/O (Serial COM, TCP Client/Server, Hex Log, ControlForge Bridge) ──
    SerialPort {
        port_name: String,
        baud_rate: u32,
        open: bool,
        hex_mode: bool,
        #[serde(skip)]
        connected: bool,
        #[serde(skip)]
        last_error: Option<String>,
    },
    TcpClient {
        host: String,
        port: u16,
        open: bool,
        hex_mode: bool,
        #[serde(skip)]
        connected: bool,
        #[serde(skip)]
        last_error: Option<String>,
    },
    TcpServer {
        port: u16,
        listening: bool,
        hex_mode: bool,
        echo_mode: bool,
        #[serde(skip)]
        clients: i64,
        #[serde(skip)]
        last_error: Option<String>,
    },
    HexLog {
        max_lines: usize,
        #[serde(skip)]
        lines: Vec<String>,
        #[serde(skip)]
        last_trig: u64,
        #[serde(skip)]
        last_clear_trig: u64,
        #[serde(skip)]
        last_line_seen: String,
    },
    ControlForgeTag {
        host: String,
        tag: String,
        poll_ms: u64,
        enabled: bool,
        #[serde(skip)]
        online: bool,
        #[serde(skip)]
        last_value: String,
        #[serde(skip)]
        last_error: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub label: String,
    pub pos: Vec2,
    pub size: Vec2,
    /// FlowStone-style `P` toggle: expose this node's live widget on parent Front Panel.
    pub show_on_panel: bool,
    /// Position inside the parent's Front Panel layout.
    pub panel_pos: Vec2,
    pub kind: NodeKind,

    // Runtime-evaluated pin values (not persisted — recomputed live on load).
    #[serde(skip)]
    pub input_values: Vec<Value>,
    #[serde(skip)]
    pub output_values: Vec<Value>,
}

impl Node {
    pub fn input_pins(&self) -> Vec<PinDef> {
        match &self.kind {
            NodeKind::Knob { .. } => vec![PinDef::new("set", PinType::Float)],
            NodeKind::Slider { .. } => vec![PinDef::new("set", PinType::Float)],
            NodeKind::Toggle { .. } => vec![PinDef::new("set", PinType::Bool)],
            NodeKind::Button { .. } => vec![],
            NodeKind::Led { .. } => vec![PinDef::new("on", PinType::Bool)],
            NodeKind::BarMeter { .. } => vec![PinDef::new("val", PinType::Float)],
            NodeKind::EditBox { .. } => vec![PinDef::new("set", PinType::String)],
            NodeKind::Dropdown { .. } => vec![PinDef::new("idx", PinType::Int)],
            NodeKind::Label { .. } => vec![PinDef::new("text", PinType::String)],
            NodeKind::DisplayWindow { .. } => vec![PinDef::new("view", PinType::View)],

            NodeKind::Add | NodeKind::Sub | NodeKind::Mul | NodeKind::Div => vec![
                PinDef::new("a", PinType::Float),
                PinDef::new("b", PinType::Float),
            ],
            NodeKind::Abs | NodeKind::Clamp { .. } | NodeKind::MapRange { .. } => {
                vec![PinDef::new("x", PinType::Float)]
            }
            NodeKind::Format { .. } => vec![PinDef::new("val", PinType::Any)],

            NodeKind::WatchFloat => vec![PinDef::new("in", PinType::Float)],
            NodeKind::WatchInt => vec![PinDef::new("in", PinType::Int)],
            NodeKind::WatchString => vec![PinDef::new("in", PinType::String)],
            NodeKind::WatchBool => vec![PinDef::new("in", PinType::Bool)],
            NodeKind::TriggerCounter { .. } => vec![
                PinDef::new("trig", PinType::Trigger),
                PinDef::new("reset", PinType::Trigger),
            ],
            NodeKind::Pulser { .. } => vec![
                PinDef::new("ms", PinType::Float),
                PinDef::new("run", PinType::Bool),
            ],
            NodeKind::Selector => vec![
                PinDef::new("idx", PinType::Int),
                PinDef::new("in0", PinType::Any),
                PinDef::new("in1", PinType::Any),
                PinDef::new("in2", PinType::Any),
            ],
            NodeKind::WirelessSend { .. } => vec![PinDef::new("in", PinType::Any)],
            NodeKind::WirelessRecv { .. } => vec![],

            NodeKind::LuaCard { in_count, .. } => (0..*in_count)
                .map(|i| PinDef::new(format!("in{}", i + 1), PinType::Any))
                .collect(),

            NodeKind::SubModule { module } => module.exposed_inputs(),
            NodeKind::ModuleIn { .. } => vec![],
            NodeKind::ModuleOut { port_name, ty } => vec![PinDef::new(port_name.clone(), *ty)],

            NodeKind::AudioOsc { .. } => vec![
                PinDef::new("freq", PinType::Float),
                PinDef::new("gain", PinType::Float),
                PinDef::new("fm", PinType::Audio),
            ],
            NodeKind::AudioLfo { .. } => vec![
                PinDef::new("rate", PinType::Float),
                PinDef::new("depth", PinType::Float),
                PinDef::new("offset", PinType::Float),
            ],
            NodeKind::AudioFilter { .. } => vec![
                PinDef::new("in", PinType::Audio),
                PinDef::new("cutoff", PinType::Float),
                PinDef::new("res", PinType::Float),
            ],
            NodeKind::AudioGain { .. } => vec![
                PinDef::new("in", PinType::Audio),
                PinDef::new("gain", PinType::Float),
            ],
            NodeKind::AudioMixer => vec![
                PinDef::new("in1", PinType::Audio),
                PinDef::new("in2", PinType::Audio),
                PinDef::new("in3", PinType::Audio),
                PinDef::new("in4", PinType::Audio),
            ],
            NodeKind::AudioDelay { .. } => vec![
                PinDef::new("in", PinType::Audio),
                PinDef::new("ms", PinType::Float),
                PinDef::new("fb", PinType::Float),
                PinDef::new("mix", PinType::Float),
            ],
            NodeKind::AudioScope | NodeKind::AudioSpectrum => vec![PinDef::new("in", PinType::Audio)],
            NodeKind::AudioIn { .. } => vec![PinDef::new("gain", PinType::Float)],
            NodeKind::AudioOut { .. } => vec![
                PinDef::new("L", PinType::Audio),
                PinDef::new("R", PinType::Audio),
                PinDef::new("gain", PinType::Float),
            ],

            NodeKind::MidiKeyboard { .. } => vec![],
            NodeKind::PolyOsc { .. } => vec![
                PinDef::new("midi", PinType::Midi),
                PinDef::new("semi", PinType::Float),
                PinDef::new("detune", PinType::Float),
                PinDef::new("gain", PinType::Float),
            ],
            NodeKind::PolyFilter { .. } => vec![
                PinDef::new("in", PinType::Poly),
                PinDef::new("cutoff", PinType::Float),
                PinDef::new("res", PinType::Float),
                PinDef::new("midi", PinType::Midi),
            ],
            NodeKind::PolyAdsr { .. } => vec![
                PinDef::new("in", PinType::Poly),
                PinDef::new("midi", PinType::Midi),
                PinDef::new("A", PinType::Float),
                PinDef::new("D", PinType::Float),
                PinDef::new("S", PinType::Float),
                PinDef::new("R", PinType::Float),
            ],
            NodeKind::PolyCombiner { .. } => vec![
                PinDef::new("in1", PinType::Poly),
                PinDef::new("in2", PinType::Poly),
            ],
            NodeKind::StepSequencer { .. } => vec![
                PinDef::new("midi_in", PinType::Midi),
                PinDef::new("bpm", PinType::Float),
                PinDef::new("play", PinType::Bool),
            ],
            NodeKind::MidiArp { .. } => vec![
                PinDef::new("midi", PinType::Midi),
                PinDef::new("bpm", PinType::Float),
                PinDef::new("on", PinType::Bool),
            ],
            NodeKind::AudioDrive { .. } => vec![
                PinDef::new("in", PinType::Audio),
                PinDef::new("drive", PinType::Float),
                PinDef::new("mix", PinType::Float),
            ],
            NodeKind::AudioChorus { .. } => vec![
                PinDef::new("in", PinType::Audio),
                PinDef::new("rate", PinType::Float),
                PinDef::new("depth", PinType::Float),
                PinDef::new("mix", PinType::Float),
            ],
            NodeKind::AudioReverb { .. } => vec![
                PinDef::new("in", PinType::Audio),
                PinDef::new("room", PinType::Float),
                PinDef::new("damp", PinType::Float),
                PinDef::new("mix", PinType::Float),
            ],
            NodeKind::DspCodeCard { .. } => vec![
                PinDef::new("in1", PinType::Audio),
                PinDef::new("in2", PinType::Audio),
                PinDef::new("p1", PinType::Float),
                PinDef::new("p2", PinType::Float),
            ],
            NodeKind::PresetManager { .. } => vec![],

            NodeKind::SerialPort { .. } => vec![
                PinDef::new("port", PinType::String),
                PinDef::new("baud", PinType::Int),
                PinDef::new("open", PinType::Bool),
                PinDef::new("data", PinType::String),
                PinDef::new("send", PinType::Trigger),
                PinDef::new("hex", PinType::Bool),
            ],
            NodeKind::TcpClient { .. } => vec![
                PinDef::new("host", PinType::String),
                PinDef::new("port", PinType::Int),
                PinDef::new("open", PinType::Bool),
                PinDef::new("data", PinType::String),
                PinDef::new("send", PinType::Trigger),
                PinDef::new("hex", PinType::Bool),
            ],
            NodeKind::TcpServer { .. } => vec![
                PinDef::new("port", PinType::Int),
                PinDef::new("listen", PinType::Bool),
                PinDef::new("data", PinType::String),
                PinDef::new("send", PinType::Trigger),
                PinDef::new("hex", PinType::Bool),
            ],
            NodeKind::HexLog { .. } => vec![
                PinDef::new("line", PinType::String),
                PinDef::new("trig", PinType::Trigger),
                PinDef::new("clear", PinType::Trigger),
            ],
            NodeKind::ControlForgeTag { .. } => vec![
                PinDef::new("host", PinType::String),
                PinDef::new("tag", PinType::String),
                PinDef::new("write", PinType::Any),
                PinDef::new("w_trig", PinType::Trigger),
            ],
        }
    }

    pub fn output_pins(&self) -> Vec<PinDef> {
        match &self.kind {
            NodeKind::Knob { .. } | NodeKind::Slider { .. } => {
                vec![PinDef::new("val", PinType::Float)]
            }
            NodeKind::Toggle { .. } => vec![PinDef::new("on", PinType::Bool)],
            NodeKind::Button { .. } => vec![
                PinDef::new("trig", PinType::Trigger),
                PinDef::new("held", PinType::Bool),
            ],
            NodeKind::Led { .. } => vec![],
            NodeKind::BarMeter { .. } => vec![],
            NodeKind::EditBox { .. } => vec![
                PinDef::new("str", PinType::String),
                PinDef::new("num", PinType::Float),
            ],
            NodeKind::Dropdown { .. } => vec![
                PinDef::new("idx", PinType::Int),
                PinDef::new("str", PinType::String),
            ],
            NodeKind::Label { .. } => vec![],
            NodeKind::DisplayWindow { .. } => vec![],

            NodeKind::Add
            | NodeKind::Sub
            | NodeKind::Mul
            | NodeKind::Div
            | NodeKind::Abs
            | NodeKind::Clamp { .. }
            | NodeKind::MapRange { .. } => vec![PinDef::new("out", PinType::Float)],
            NodeKind::Format { .. } => vec![PinDef::new("str", PinType::String)],

            NodeKind::WatchFloat => vec![PinDef::new("out", PinType::Float)],
            NodeKind::WatchInt => vec![PinDef::new("out", PinType::Int)],
            NodeKind::WatchString => vec![PinDef::new("out", PinType::String)],
            NodeKind::WatchBool => vec![PinDef::new("out", PinType::Bool)],
            NodeKind::TriggerCounter { .. } => vec![PinDef::new("n", PinType::Int)],
            NodeKind::Pulser { .. } => vec![
                PinDef::new("trig", PinType::Trigger),
                PinDef::new("led", PinType::Bool),
            ],
            NodeKind::Selector => vec![PinDef::new("out", PinType::Any)],
            NodeKind::WirelessSend { .. } => vec![],
            NodeKind::WirelessRecv { .. } => vec![PinDef::new("out", PinType::Any)],

            NodeKind::LuaCard {
                out_count,
                has_view,
                ..
            } => {
                let mut pins = Vec::new();
                if *has_view {
                    pins.push(PinDef::new("view", PinType::View));
                }
                for i in 0..*out_count {
                    pins.push(PinDef::new(format!("out{}", i + 1), PinType::Any));
                }
                pins
            }

            NodeKind::SubModule { module } => module.exposed_outputs(),
            NodeKind::ModuleIn { port_name, ty } => vec![PinDef::new(port_name.clone(), *ty)],
            NodeKind::ModuleOut { .. } => vec![],

            NodeKind::AudioOsc { .. }
            | NodeKind::AudioFilter { .. }
            | NodeKind::AudioGain { .. }
            | NodeKind::AudioMixer
            | NodeKind::AudioDelay { .. }
            | NodeKind::AudioScope
            | NodeKind::AudioSpectrum
            | NodeKind::AudioIn { .. }
            | NodeKind::PolyCombiner { .. }
            | NodeKind::AudioDrive { .. }
            | NodeKind::AudioChorus { .. }
            | NodeKind::AudioReverb { .. }
            | NodeKind::DspCodeCard { .. } => vec![PinDef::new("out", PinType::Audio)],
            NodeKind::StepSequencer { .. } => vec![
                PinDef::new("midi", PinType::Midi),
                PinDef::new("step", PinType::Int),
                PinDef::new("trig", PinType::Trigger),
            ],
            NodeKind::MidiArp { .. } => vec![PinDef::new("midi", PinType::Midi)],
            NodeKind::PresetManager { .. } => vec![PinDef::new("idx", PinType::Int)],
            NodeKind::AudioLfo { .. } => vec![
                PinDef::new("val", PinType::Float),
                PinDef::new("sig", PinType::Audio),
            ],
            NodeKind::AudioOut { .. } => vec![],

            NodeKind::MidiKeyboard { .. } => vec![
                PinDef::new("midi", PinType::Midi),
                PinDef::new("gate", PinType::Bool),
                PinDef::new("note", PinType::Int),
            ],
            NodeKind::PolyOsc { .. } | NodeKind::PolyFilter { .. } | NodeKind::PolyAdsr { .. } => {
                vec![PinDef::new("out", PinType::Poly)]
            }

            NodeKind::SerialPort { .. } | NodeKind::TcpClient { .. } => vec![
                PinDef::new("open", PinType::Bool),
                PinDef::new("rx", PinType::String),
                PinDef::new("rx_trig", PinType::Trigger),
                PinDef::new("log", PinType::String),
            ],
            NodeKind::TcpServer { .. } => vec![
                PinDef::new("clients", PinType::Int),
                PinDef::new("rx", PinType::String),
                PinDef::new("rx_trig", PinType::Trigger),
                PinDef::new("log", PinType::String),
            ],
            NodeKind::HexLog { .. } => vec![PinDef::new("count", PinType::Int)],
            NodeKind::ControlForgeTag { .. } => vec![
                PinDef::new("val", PinType::Float),
                PinDef::new("str", PinType::String),
                PinDef::new("bool", PinType::Bool),
                PinDef::new("online", PinType::Bool),
                PinDef::new("rx_trig", PinType::Trigger),
            ],
        }
    }

    pub fn ensure_pin_buffers(&mut self) {
        let ins = self.input_pins();
        if self.input_values.len() != ins.len() {
            self.input_values = ins.iter().map(|p| Value::default_for(p.ty)).collect();
        }
        let outs = self.output_pins();
        if self.output_values.len() != outs.len() {
            self.output_values = outs.iter().map(|p| Value::default_for(p.ty)).collect();
        }
    }

    pub fn is_gui_widget(&self) -> bool {
        matches!(
            self.kind,
            NodeKind::Knob { .. }
                | NodeKind::Slider { .. }
                | NodeKind::Toggle { .. }
                | NodeKind::Button { .. }
                | NodeKind::Led { .. }
                | NodeKind::BarMeter { .. }
                | NodeKind::EditBox { .. }
                | NodeKind::Dropdown { .. }
                | NodeKind::Label { .. }
                | NodeKind::DisplayWindow { .. }
                | NodeKind::TriggerCounter { .. }
                | NodeKind::SubModule { .. }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Wire {
    pub id: WireId,
    pub from_node: NodeId,
    pub from_pin: usize,
    pub to_node: NodeId,
    pub to_pin: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Module {
    pub name: String,
    pub panel_size: Vec2,
    pub panel_bg: String,
    pub nodes: Vec<Node>,
    pub wires: Vec<Wire>,
    pub next_id: u64,
}

impl Module {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            panel_size: Vec2::new(560.0, 420.0),
            panel_bg: "#16263a".to_string(),
            nodes: Vec::new(),
            wires: Vec::new(),
            next_id: 1,
        }
    }

    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_node(&mut self, mut node: Node) -> NodeId {
        let id = self.alloc_id();
        node.id = id;
        node.ensure_pin_buffers();
        self.nodes.push(node);
        id
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn connect(
        &mut self,
        from_node: NodeId,
        from_pin: usize,
        to_node: NodeId,
        to_pin: usize,
    ) -> Result<WireId, String> {
        if from_node == to_node {
            return Err("Cannot wire a node directly to itself".into());
        }
        let from_ty = self
            .node(from_node)
            .and_then(|n| n.output_pins().get(from_pin).map(|p| p.ty))
            .ok_or_else(|| "Invalid output pin".to_string())?;
        let to_ty = self
            .node(to_node)
            .and_then(|n| n.input_pins().get(to_pin).map(|p| p.ty))
            .ok_or_else(|| "Invalid input pin".to_string())?;

        if !from_ty.compatible_with(to_ty) {
            return Err(format!(
                "Incompatible pin types: {} -> {}",
                from_ty.display_name(),
                to_ty.display_name()
            ));
        }

        // Single-driver rule on input pins (keeps event dataflow deterministic; replaces old wire).
        self.wires
            .retain(|w| !(w.to_node == to_node && w.to_pin == to_pin));

        let id = self.alloc_id();
        self.wires.push(Wire {
            id,
            from_node,
            from_pin,
            to_node,
            to_pin,
        });
        Ok(id)
    }

    pub fn remove_node(&mut self, id: NodeId) {
        self.nodes.retain(|n| n.id != id);
        self.wires.retain(|w| w.from_node != id && w.to_node != id);
    }

    pub fn remove_wire(&mut self, id: WireId) {
        self.wires.retain(|w| w.id != id);
    }

    pub fn disconnect_input(&mut self, node_id: NodeId, pin_idx: usize) {
        self.wires
            .retain(|w| !(w.to_node == node_id && w.to_pin == pin_idx));
    }

    pub fn exposed_inputs(&self) -> Vec<PinDef> {
        self.nodes
            .iter()
            .filter_map(|n| match &n.kind {
                NodeKind::ModuleIn { port_name, ty } => Some(PinDef::new(port_name.clone(), *ty)),
                _ => None,
            })
            .collect()
    }

    pub fn exposed_outputs(&self) -> Vec<PinDef> {
        self.nodes
            .iter()
            .filter_map(|n| match &n.kind {
                NodeKind::ModuleOut { port_name, ty } => Some(PinDef::new(port_name.clone(), *ty)),
                _ => None,
            })
            .collect()
    }

    /// Group a set of selected node IDs into a brand-new nested `SubModule`,
    /// preserving internal wires and auto-creating `ModuleIn`/`ModuleOut` boundary ports.
    pub fn group_selection(&mut self, selected: &[NodeId], name: impl Into<String>) -> Option<NodeId> {
        if selected.is_empty() {
            return None;
        }
        let sel_set: std::collections::HashSet<NodeId> = selected.iter().copied().collect();
        let mut child_mod = Module::new(name);

        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut id_map: HashMap<NodeId, NodeId> = HashMap::new();

        for n in &self.nodes {
            if sel_set.contains(&n.id) {
                min_x = min_x.min(n.pos.x);
                min_y = min_y.min(n.pos.y);
            }
        }
        if !min_x.is_finite() {
            return None;
        }

        // Move selected nodes into child module (shifted neatly near origin).
        let mut moved_nodes = Vec::new();
        self.nodes.retain(|n| {
            if sel_set.contains(&n.id) {
                moved_nodes.push(n.clone());
                false
            } else {
                true
            }
        });

        for mut n in moved_nodes {
            let old_id = n.id;
            n.pos.x = n.pos.x - min_x + 140.0;
            n.pos.y = n.pos.y - min_y + 80.0;
            let new_id = child_mod.add_node(n);
            id_map.insert(old_id, new_id);
        }

        // Partition wires into internal, incoming, outgoing, and untouched.
        let mut kept_wires = Vec::new();
        let mut incoming: Vec<(NodeId, usize, NodeId, usize, PinType)> = Vec::new();
        let mut outgoing: Vec<(NodeId, usize, NodeId, usize, PinType)> = Vec::new();

        for w in self.wires.drain(..) {
            let from_in = sel_set.contains(&w.from_node);
            let to_in = sel_set.contains(&w.to_node);
            match (from_in, to_in) {
                (true, true) => {
                    let _ = child_mod.connect(
                        id_map[&w.from_node],
                        w.from_pin,
                        id_map[&w.to_node],
                        w.to_pin,
                    );
                }
                (false, true) => {
                    let ty = child_mod
                        .node(id_map[&w.to_node])
                        .and_then(|n| n.input_pins().get(w.to_pin).map(|p| p.ty))
                        .unwrap_or(PinType::Any);
                    incoming.push((w.from_node, w.from_pin, id_map[&w.to_node], w.to_pin, ty));
                }
                (true, false) => {
                    let ty = child_mod
                        .node(id_map[&w.from_node])
                        .and_then(|n| n.output_pins().get(w.from_pin).map(|p| p.ty))
                        .unwrap_or(PinType::Any);
                    outgoing.push((id_map[&w.from_node], w.from_pin, w.to_node, w.to_pin, ty));
                }
                (false, false) => kept_wires.push(w),
            }
        }
        self.wires = kept_wires;

        // Create ModuleIn nodes for incoming edges.
        let mut ext_in_links = Vec::new();
        for (idx, (ext_from, ext_fpin, int_to, int_tpin, ty)) in incoming.into_iter().enumerate() {
            let mut mi = make_node(
                NodeKind::ModuleIn {
                    port_name: format!("in{}", idx + 1),
                    ty,
                },
                format!("In {}", idx + 1),
                Vec2::new(20.0, 80.0 + idx as f32 * 60.0),
            );
            mi.show_on_panel = false;
            let mi_id = child_mod.add_node(mi);
            let _ = child_mod.connect(mi_id, 0, int_to, int_tpin);
            ext_in_links.push((ext_from, ext_fpin, idx));
        }

        // Create ModuleOut nodes for outgoing edges.
        let mut ext_out_links = Vec::new();
        for (idx, (int_from, int_fpin, ext_to, ext_tpin, ty)) in outgoing.into_iter().enumerate() {
            let mut mo = make_node(
                NodeKind::ModuleOut {
                    port_name: format!("out{}", idx + 1),
                    ty,
                },
                format!("Out {}", idx + 1),
                Vec2::new(560.0, 80.0 + idx as f32 * 60.0),
            );
            mo.show_on_panel = false;
            let mo_id = child_mod.add_node(mo);
            let _ = child_mod.connect(int_from, int_fpin, mo_id, 0);
            ext_out_links.push((idx, ext_to, ext_tpin));
        }

        let sub_label = child_mod.name.clone();
        let sub_node = make_node(
            NodeKind::SubModule {
                module: Box::new(child_mod),
            },
            sub_label,
            Vec2::new(min_x, min_y),
        );
        let sub_id = self.add_node(sub_node);

        for (ext_from, ext_fpin, sub_in_pin) in ext_in_links {
            let _ = self.connect(ext_from, ext_fpin, sub_id, sub_in_pin);
        }
        for (sub_out_pin, ext_to, ext_tpin) in ext_out_links {
            let _ = self.connect(sub_id, sub_out_pin, ext_to, ext_tpin);
        }

        Some(sub_id)
    }

    /// Cleanly lay out every node left-to-right by topological depth with
    /// generous horizontal/vertical padding and zero overlaps.
    pub fn auto_layout(&mut self) {
        if self.nodes.is_empty() {
            return;
        }
        let ids: Vec<NodeId> = self.nodes.iter().map(|n| n.id).collect();
        let mut depth: HashMap<NodeId, usize> = ids.iter().map(|&id| (id, 0)).collect();

        // Longest-path layering (bounded iterations so cycles never loop).
        let max_iters = ids.len().min(32);
        for _ in 0..max_iters {
            let mut changed = false;
            for w in &self.wires {
                if let (Some(&df), Some(&dt)) = (depth.get(&w.from_node), depth.get(&w.to_node)) {
                    if df + 1 > dt {
                        depth.insert(w.to_node, df + 1);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }

        // Group nodes by column (layer), keeping existing vertical order stable within each column.
        let max_layer = depth.values().copied().max().unwrap_or(0);
        let mut columns: Vec<Vec<NodeId>> = vec![Vec::new(); max_layer + 1];
        for n in &self.nodes {
            let col = depth.get(&n.id).copied().unwrap_or(0);
            columns[col].push(n.id);
        }
        for col in &mut columns {
            col.sort_by(|a, b| {
                let ya = self.node(*a).map(|n| n.pos.y).unwrap_or(0.0);
                let yb = self.node(*b).map(|n| n.pos.y).unwrap_or(0.0);
                ya.partial_cmp(&yb).unwrap_or(std::cmp::Ordering::Equal)
            });
        }

        let col_gap = 64.0_f32;
        let row_gap = 34.0_f32;
        let mut cursor_x = 32.0_f32;

        for col in columns {
            if col.is_empty() {
                continue;
            }
            let col_w = col
                .iter()
                .filter_map(|id| self.node(*id).map(|n| n.size.x))
                .fold(80.0_f32, f32::max);
            let mut cursor_y = 32.0_f32;
            for id in col {
                if let Some(n) = self.node_mut(id) {
                    n.pos = Vec2::new(cursor_x, cursor_y);
                    cursor_y += n.size.y + row_gap;
                }
            }
            cursor_x += col_w + col_gap;
        }
    }

    /// Snapshot every controllable widget/synth parameter in this module wirelessly by label.
    pub fn capture_preset(&self, name: impl Into<String>) -> PresetEntry {
        let mut params = HashMap::new();
        for n in &self.nodes {
            match &n.kind {
                NodeKind::Knob { value, .. } | NodeKind::Slider { value, .. } => {
                    params.insert(n.label.clone(), PresetVal::Float(*value));
                }
                NodeKind::Toggle { state } => {
                    params.insert(n.label.clone(), PresetVal::Bool(*state));
                }
                NodeKind::AudioOsc { waveform, .. } | NodeKind::PolyOsc { waveform, .. } => {
                    params.insert(n.label.clone(), PresetVal::Wave(*waveform));
                }
                NodeKind::AudioFilter { mode, .. } | NodeKind::PolyFilter { mode, .. } => {
                    params.insert(n.label.clone(), PresetVal::Filter(*mode));
                }
                NodeKind::AudioDrive { mode, .. } => {
                    params.insert(n.label.clone(), PresetVal::Drive(*mode));
                }
                NodeKind::StepSequencer {
                    bpm,
                    step_count,
                    steps_active,
                    steps_note,
                    ..
                } => {
                    params.insert(
                        n.label.clone(),
                        PresetVal::Seq {
                            bpm: *bpm,
                            step_count: *step_count,
                            active: steps_active.clone(),
                            notes: steps_note.clone(),
                        },
                    );
                }
                _ => {}
            }
        }
        PresetEntry {
            name: name.into(),
            params,
        }
    }

    /// Recall a wireless preset across every matching node in this module.
    pub fn apply_preset(&mut self, preset: &PresetEntry) {
        for n in &mut self.nodes {
            let Some(val) = preset.params.get(&n.label) else {
                continue;
            };
            match (&mut n.kind, val) {
                (NodeKind::Knob { value, min, max, .. }, PresetVal::Float(v))
                | (NodeKind::Slider { value, min, max }, PresetVal::Float(v)) => {
                    *value = v.clamp(*min, *max);
                }
                (NodeKind::Toggle { state }, PresetVal::Bool(b)) => {
                    *state = *b;
                }
                (NodeKind::AudioOsc { waveform, .. }, PresetVal::Wave(w))
                | (NodeKind::PolyOsc { waveform, .. }, PresetVal::Wave(w)) => {
                    *waveform = *w;
                }
                (NodeKind::AudioFilter { mode, .. }, PresetVal::Filter(fm))
                | (NodeKind::PolyFilter { mode, .. }, PresetVal::Filter(fm)) => {
                    *mode = *fm;
                }
                (NodeKind::AudioDrive { mode, .. }, PresetVal::Drive(dm)) => {
                    *mode = *dm;
                }
                (
                    NodeKind::StepSequencer {
                        bpm,
                        step_count,
                        steps_active,
                        steps_note,
                        current_step,
                        ..
                    },
                    PresetVal::Seq {
                        bpm: pbpm,
                        step_count: plen,
                        active,
                        notes,
                    },
                ) => {
                    *bpm = pbpm.clamp(40.0, 240.0);
                    *step_count = (*plen).clamp(1, MAX_SEQ_STEPS);
                    if *current_step >= *step_count {
                        *current_step = 0;
                    }
                    let (_, a, nts, _) = make_seq_buffers(*step_count, active, notes);
                    *steps_active = a;
                    *steps_note = nts;
                }
                _ => {}
            }
        }
    }
}

/// Top-level saved project file.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Schematic {
    pub schema_version: u32,
    pub title: String,
    pub root: Module,
}

impl Schematic {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            schema_version: 1,
            title: title.into(),
            root: Module::new("Top"),
        }
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        let mut sc: Self = serde_json::from_str(s)?;
        ensure_all_buffers(&mut sc.root);
        Ok(sc)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        let json = self.to_json_pretty().map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| e.to_string())
    }

    pub fn load_from_file(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        Self::from_json(&text).map_err(|e| e.to_string())
    }

    /// Navigate down a breadcrumb path of nested `SubModule` node IDs.
    pub fn module_at(&self, path: &[NodeId]) -> Option<&Module> {
        let mut cur = &self.root;
        for &id in path {
            let node = cur.node(id)?;
            match &node.kind {
                NodeKind::SubModule { module } => cur = module,
                _ => return None,
            }
        }
        Some(cur)
    }

    pub fn module_at_mut(&mut self, path: &[NodeId]) -> Option<&mut Module> {
        let mut cur = &mut self.root;
        for &id in path {
            let node = cur.node_mut(id)?;
            match &mut node.kind {
                NodeKind::SubModule { module } => cur = module,
                _ => return None,
            }
        }
        Some(cur)
    }
}

fn ensure_all_buffers(m: &mut Module) {
    for n in &mut m.nodes {
        n.ensure_pin_buffers();
        if let NodeKind::StepSequencer {
            step_count,
            steps_active,
            steps_note,
            steps_accent,
            ..
        } = &mut n.kind
        {
            if *step_count == 0 || *step_count > MAX_SEQ_STEPS {
                *step_count = 64;
            }
            if steps_active.len() < MAX_SEQ_STEPS {
                let (_, a, nts, acc) = make_seq_buffers(*step_count, steps_active, steps_note);
                *steps_active = a;
                *steps_note = nts;
                *steps_accent = acc;
            }
        }
        if let NodeKind::SubModule { module } = &mut n.kind {
            ensure_all_buffers(module);
        }
    }
}

/// Export a single self-contained native executable by copying `runner_bin`
/// and appending `<json bytes><u64 LE len><BUNDLE_MAGIC>`.
pub fn export_standalone_bundle(
    schematic: &Schematic,
    runner_bin: &Path,
    dest_path: &Path,
) -> Result<(), String> {
    let payload = schematic.to_json_pretty().map_err(|e| e.to_string())?;
    let payload_bytes = payload.as_bytes();

    let mut runner_bytes = std::fs::read(runner_bin)
        .map_err(|e| format!("Could not read runner template {}: {}", runner_bin.display(), e))?;
    runner_bytes.extend_from_slice(payload_bytes);
    runner_bytes.extend_from_slice(&(payload_bytes.len() as u64).to_le_bytes());
    runner_bytes.extend_from_slice(BUNDLE_MAGIC);

    let mut f = std::fs::File::create(dest_path).map_err(|e| e.to_string())?;
    f.write_all(&runner_bytes).map_err(|e| e.to_string())?;
    drop(f);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(dest_path, perms).map_err(|e| e.to_string())?;
    }

    Ok(())
}

/// Export a self-contained **CLAP (`.clap`)** DAW plugin by bundling `schematic`
/// into the compiled `ff-plugin` shared library (`libff_plugin.so` / `ff_plugin.dll`).
pub fn export_clap_plugin(
    schematic: &Schematic,
    plugin_lib: &Path,
    dest_clap_path: &Path,
) -> Result<(), String> {
    if let Some(parent) = dest_clap_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    export_standalone_bundle(schematic, plugin_lib, dest_clap_path)
}

/// Export a standard **VST3 (`.vst3`)** DAW plugin bundle directory containing
/// the compiled `ff-plugin` binary with `schematic` embedded (minus all docs).
///
/// Layout on Linux x86_64: `<name>.vst3/Contents/x86_64-linux/<name>.so`
/// Layout on Windows x86_64: `<name>.vst3/Contents/x86_64-win/<name>.vst3`
pub fn export_vst3_bundle(
    schematic: &Schematic,
    plugin_lib: &Path,
    dest_vst3_dir: &Path,
) -> Result<std::path::PathBuf, String> {
    let stem = dest_vst3_dir
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("synth_plugin");

    let (arch_dir, bin_name) = if cfg!(target_os = "windows") {
        ("x86_64-win", format!("{}.vst3", stem))
    } else if cfg!(target_os = "macos") {
        ("MacOS", stem.to_string())
    } else if cfg!(target_arch = "aarch64") {
        ("aarch64-linux", format!("{}.so", stem))
    } else {
        ("x86_64-linux", format!("{}.so", stem))
    };

    let bin_dir = dest_vst3_dir.join("Contents").join(arch_dir);
    std::fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;
    let bin_path = bin_dir.join(&bin_name);
    export_standalone_bundle(schematic, plugin_lib, &bin_path)?;
    // Also write a sidecar schematic.ffp next to the binary for easy inspection / fallback.
    let _ = schematic.save_to_file(&bin_dir.join("schematic.ffp"));
    #[cfg(target_os = "macos")]
    {
        let plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>{}</string><key>CFBundleIdentifier</key><string>org.ffstudio.vst3.{}</string><key>CFBundlePackageType</key><string>BNDL</string><key>CFBundleVersion</key><string>0.1.0</string></dict></plist>\n",
            stem, stem
        );
        let _ = std::fs::write(dest_vst3_dir.join("Contents").join("Info.plist"), plist);
    }
    Ok(bin_path)
}

/// Check whether an executable file (usually `std::env::current_exe()`) has an
/// appended schematic bundle trailer; if so, load and return it.
pub fn read_embedded_bundle(exe_path: &Path) -> Result<Option<Schematic>, String> {
    let mut f = std::fs::File::open(exe_path).map_err(|e| e.to_string())?;
    let file_len = f.metadata().map_err(|e| e.to_string())?.len();
    if file_len < 16 {
        return Ok(None);
    }
    f.seek(SeekFrom::End(-16)).map_err(|e| e.to_string())?;
    let mut trailer = [0u8; 16];
    f.read_exact(&mut trailer).map_err(|e| e.to_string())?;
    if &trailer[8..16] != BUNDLE_MAGIC {
        return Ok(None);
    }
    let payload_len = u64::from_le_bytes(trailer[0..8].try_into().unwrap());
    if payload_len == 0 || payload_len + 16 > file_len {
        return Err("Corrupt embedded schematic bundle length".into());
    }
    f.seek(SeekFrom::End(-((payload_len + 16) as i64)))
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; payload_len as usize];
    f.read_exact(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8(buf).map_err(|e| e.to_string())?;
    let sc = Schematic::from_json(&text).map_err(|e| e.to_string())?;
    Ok(Some(sc))
}

/// Helper to construct a cleanly sized default `Node` for any `NodeKind`.
pub fn make_node(kind: NodeKind, label: impl Into<String>, pos: Vec2) -> Node {
    let (size, show_on_panel) = match &kind {
        NodeKind::Knob { .. } => (Vec2::new(88.0, 96.0), true),
        NodeKind::Slider { .. } => (Vec2::new(150.0, 56.0), true),
        NodeKind::Toggle { .. } => (Vec2::new(86.0, 56.0), true),
        NodeKind::Button { .. } => (Vec2::new(104.0, 48.0), true),
        NodeKind::Led { .. } => (Vec2::new(66.0, 56.0), true),
        NodeKind::BarMeter { .. } => (Vec2::new(72.0, 152.0), true),
        NodeKind::EditBox { .. } => (Vec2::new(150.0, 52.0), true),
        NodeKind::Dropdown { .. } => (Vec2::new(154.0, 52.0), true),
        NodeKind::Label { .. } => (Vec2::new(140.0, 38.0), true),
        NodeKind::DisplayWindow { width, height } => (Vec2::new(*width, *height), true),
        NodeKind::TriggerCounter { .. } => (Vec2::new(124.0, 54.0), true),
        NodeKind::Pulser { .. } => (Vec2::new(136.0, 68.0), false),
        NodeKind::LuaCard { .. } => (Vec2::new(340.0, 220.0), false),
        NodeKind::SubModule { .. } => (Vec2::new(176.0, 118.0), true),
        NodeKind::WatchFloat | NodeKind::WatchInt | NodeKind::WatchBool => {
            (Vec2::new(108.0, 40.0), false)
        }
        NodeKind::WatchString => (Vec2::new(168.0, 40.0), false),
        NodeKind::Format { .. } => (Vec2::new(146.0, 52.0), false),
        NodeKind::MapRange { .. } | NodeKind::Clamp { .. } => (Vec2::new(128.0, 56.0), false),
        NodeKind::WirelessSend { .. } | NodeKind::WirelessRecv { .. } => {
            (Vec2::new(124.0, 44.0), false)
        }
        NodeKind::ModuleIn { .. } | NodeKind::ModuleOut { .. } => (Vec2::new(96.0, 40.0), false),
        NodeKind::AudioOsc { .. } => (Vec2::new(152.0, 82.0), false),
        NodeKind::AudioLfo { .. } => (Vec2::new(152.0, 78.0), false),
        NodeKind::AudioFilter { .. } => (Vec2::new(152.0, 82.0), false),
        NodeKind::AudioGain { .. } => (Vec2::new(112.0, 58.0), false),
        NodeKind::AudioMixer => (Vec2::new(104.0, 96.0), false),
        NodeKind::AudioDelay { .. } => (Vec2::new(144.0, 96.0), false),
        NodeKind::AudioScope => (Vec2::new(236.0, 148.0), true),
        NodeKind::AudioSpectrum => (Vec2::new(260.0, 148.0), true),
        NodeKind::AudioIn { .. } => (Vec2::new(152.0, 82.0), true),
        NodeKind::AudioOut { .. } => (Vec2::new(160.0, 92.0), true),
        NodeKind::MidiKeyboard { .. } => (Vec2::new(340.0, 118.0), true),
        NodeKind::PolyOsc { .. } => (Vec2::new(160.0, 94.0), false),
        NodeKind::PolyFilter { .. } => (Vec2::new(160.0, 94.0), false),
        NodeKind::PolyAdsr { .. } => (Vec2::new(186.0, 128.0), true),
        NodeKind::PolyCombiner { .. } => (Vec2::new(118.0, 68.0), false),
        NodeKind::StepSequencer { .. } => (Vec2::new(450.0, 184.0), true),
        NodeKind::MidiArp { .. } => (Vec2::new(186.0, 92.0), true),
        NodeKind::AudioDrive { .. } => (Vec2::new(164.0, 84.0), false),
        NodeKind::AudioChorus { .. } => (Vec2::new(150.0, 84.0), false),
        NodeKind::AudioReverb { .. } => (Vec2::new(150.0, 84.0), false),
        NodeKind::DspCodeCard { .. } => (Vec2::new(310.0, 172.0), false),
        NodeKind::PresetManager { .. } => (Vec2::new(224.0, 82.0), true),
        NodeKind::SerialPort { .. } => (Vec2::new(226.0, 146.0), true),
        NodeKind::TcpClient { .. } => (Vec2::new(220.0, 142.0), true),
        NodeKind::TcpServer { .. } => (Vec2::new(210.0, 132.0), false),
        NodeKind::HexLog { .. } => (Vec2::new(280.0, 174.0), true),
        NodeKind::ControlForgeTag { .. } => (Vec2::new(236.0, 136.0), true),
        _ => (Vec2::new(88.0, 48.0), false),
    };

    let mut n = Node {
        id: 0,
        label: label.into(),
        pos,
        size,
        show_on_panel,
        panel_pos: Vec2::new(24.0, 24.0),
        kind,
        input_values: Vec::new(),
        output_values: Vec::new(),
    };
    n.ensure_pin_buffers();
    n
}

/// Toolbox catalog entry used by the dual-axis Toolbox UI.
pub struct CatalogItem {
    pub id: &'static str,
    pub name: &'static str,
    pub category: Category,
    pub summary: &'static str,
    pub pin_types: &'static [PinType],
    pub builder: fn(Vec2) -> Node,
}

pub fn catalog() -> &'static [CatalogItem] {
    static ITEMS: &[CatalogItem] = &[
        // ── GUI ──
        CatalogItem {
            id: "knob",
            name: "Knob",
            category: Category::Gui,
            summary: "Rotary control with live arc gauge (0..1 default)",
            pin_types: &[PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::Knob {
                        value: 0.5,
                        min: 0.0,
                        max: 1.0,
                        unit: String::new(),
                    },
                    "Knob",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "slider",
            name: "Slider",
            category: Category::Gui,
            summary: "Horizontal linear fader",
            pin_types: &[PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::Slider {
                        value: 0.5,
                        min: 0.0,
                        max: 1.0,
                    },
                    "Slider",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "toggle",
            name: "Toggle Switch",
            category: Category::Gui,
            summary: "Latched ON/OFF boolean switch",
            pin_types: &[PinType::Bool],
            builder: |pos| make_node(NodeKind::Toggle { state: false }, "Toggle", pos),
        },
        CatalogItem {
            id: "button",
            name: "Push Button",
            category: Category::Gui,
            summary: "Emits a Trigger pulse on click + Held Bool",
            pin_types: &[PinType::Trigger, PinType::Bool],
            builder: |pos| {
                make_node(
                    NodeKind::Button {
                        caption: "Trigger".into(),
                        pulse_count: 0,
                        held: false,
                    },
                    "Button",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "led",
            name: "LED Indicator",
            category: Category::Gui,
            summary: "Glowing status indicator",
            pin_types: &[PinType::Bool],
            builder: |pos| {
                make_node(
                    NodeKind::Led {
                        color_on: "#38e06c".into(),
                    },
                    "LED",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "barmeter",
            name: "Bar Meter",
            category: Category::Gui,
            summary: "Segmented vertical bar graph meter",
            pin_types: &[PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::BarMeter {
                        min: 0.0,
                        max: 100.0,
                        bipolar: false,
                    },
                    "Bar Meter",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "editbox",
            name: "Edit Box",
            category: Category::Gui,
            summary: "Editable text/number field (outputs String & Float)",
            pin_types: &[PinType::String, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::EditBox {
                        text: "250".into(),
                    },
                    "Edit Box",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "dropdown",
            name: "Dropdown",
            category: Category::Gui,
            summary: "Option selector (outputs Int index & String)",
            pin_types: &[PinType::Int, PinType::String],
            builder: |pos| {
                make_node(
                    NodeKind::Dropdown {
                        options: vec![
                            "Read X Pos".into(),
                            "Read Y Pos".into(),
                            "Set Address".into(),
                        ],
                        selected: 0,
                    },
                    "Command",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "label",
            name: "Label",
            category: Category::Gui,
            summary: "Static or dynamically driven panel label",
            pin_types: &[PinType::String],
            builder: |pos| {
                make_node(
                    NodeKind::Label {
                        text: "Instrument Panel".into(),
                        font_size: 14.0,
                    },
                    "Label",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "display_window",
            name: "Display Window",
            category: Category::Gui,
            summary: "Live vector canvas driven by a Lua Card View pin",
            pin_types: &[PinType::View],
            builder: |pos| {
                make_node(
                    NodeKind::DisplayWindow {
                        width: 220.0,
                        height: 200.0,
                    },
                    "Display Window",
                    pos,
                )
            },
        },
        // ── Hardware & Network I/O ──
        CatalogItem {
            id: "serial_port",
            name: "Serial COM Port",
            category: Category::Io,
            summary: "Live OS COM/ttyUSB/ttyACM port with baud, Hex/ASCII, TX/RX",
            pin_types: &[PinType::String, PinType::Int, PinType::Bool, PinType::Trigger],
            builder: |pos| {
                make_node(
                    NodeKind::SerialPort {
                        port_name: if cfg!(windows) {
                            "COM1".into()
                        } else {
                            "/dev/ttyUSB0".into()
                        },
                        baud_rate: 38_400,
                        open: false,
                        hex_mode: true,
                        connected: false,
                        last_error: None,
                    },
                    "Serial COM",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "tcp_client",
            name: "TCP Client",
            category: Category::Io,
            summary: "Live TCP socket client with Hex/ASCII framing & auto-reconnect",
            pin_types: &[PinType::String, PinType::Int, PinType::Bool, PinType::Trigger],
            builder: |pos| {
                make_node(
                    NodeKind::TcpClient {
                        host: "127.0.0.1".into(),
                        port: 5302,
                        open: false,
                        hex_mode: true,
                        connected: false,
                        last_error: None,
                    },
                    "TCP Client",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "tcp_server",
            name: "TCP Server",
            category: Category::Io,
            summary: "Live TCP listener (optional Echo loopback for bench testing)",
            pin_types: &[PinType::String, PinType::Int, PinType::Bool, PinType::Trigger],
            builder: |pos| {
                make_node(
                    NodeKind::TcpServer {
                        port: 5302,
                        listening: false,
                        hex_mode: true,
                        echo_mode: true,
                        clients: 0,
                        last_error: None,
                    },
                    "TCP Server",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "hex_log",
            name: "Hex / Text Log",
            category: Category::Io,
            summary: "Scrolling TX/RX replies terminal (panel-ready via P)",
            pin_types: &[PinType::String, PinType::Trigger, PinType::Int],
            builder: |pos| {
                make_node(
                    NodeKind::HexLog {
                        max_lines: 120,
                        lines: Vec::new(),
                        last_trig: 0,
                        last_clear_trig: 0,
                        last_line_seen: String::new(),
                    },
                    "Replies Log",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "controlforge_tag",
            name: "ControlForge Tag",
            category: Category::Io,
            summary: "Live REST read/write bridge to any ControlForge PLC tag",
            pin_types: &[PinType::Float, PinType::String, PinType::Bool, PinType::Trigger],
            builder: |pos| {
                make_node(
                    NodeKind::ControlForgeTag {
                        host: "127.0.0.1:8080".into(),
                        tag: "Main.Angle".into(),
                        poll_ms: 250,
                        enabled: false,
                        online: false,
                        last_value: String::new(),
                        last_error: None,
                    },
                    "ControlForge Tag",
                    pos,
                )
            },
        },
        // ── Audio / DSP (Blue real-time mono streams) ──
        CatalogItem {
            id: "audio_osc",
            name: "Oscillator",
            category: Category::Audio,
            summary: "48 kHz Sine / Saw / Square / Tri generator (FM input)",
            pin_types: &[PinType::Audio, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::AudioOsc {
                        waveform: OscWave::Saw,
                        freq: 220.0,
                        gain: 0.6,
                    },
                    "Oscillator",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "audio_lfo",
            name: "LFO Modulator",
            category: Category::Audio,
            summary: "Low-frequency oscillator (Green Float + Blue Audio out)",
            pin_types: &[PinType::Float, PinType::Audio],
            builder: |pos| {
                make_node(
                    NodeKind::AudioLfo {
                        waveform: OscWave::Sine,
                        rate_hz: 0.6,
                        depth: 650.0,
                        offset: 900.0,
                        phase: 0.0,
                    },
                    "LFO",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "audio_filter",
            name: "SVF Filter",
            category: Category::Audio,
            summary: "Resonant Low-Pass / Band-Pass / High-Pass filter",
            pin_types: &[PinType::Audio, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::AudioFilter {
                        mode: FilterMode::LowPass,
                        cutoff_hz: 1100.0,
                        resonance: 0.45,
                    },
                    "SVF Filter",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "audio_gain",
            name: "Gain / VCA",
            category: Category::Audio,
            summary: "Voltage-controlled audio amplifier",
            pin_types: &[PinType::Audio, PinType::Float],
            builder: |pos| make_node(NodeKind::AudioGain { gain: 0.7 }, "VCA Gain", pos),
        },
        CatalogItem {
            id: "audio_mixer",
            name: "Audio Mixer (4ch)",
            category: Category::Audio,
            summary: "Sums up to 4 Blue audio streams",
            pin_types: &[PinType::Audio],
            builder: |pos| make_node(NodeKind::AudioMixer, "Mixer", pos),
        },
        CatalogItem {
            id: "audio_delay",
            name: "Echo / Delay",
            category: Category::Audio,
            summary: "Feedback delay line (ms, feedback, wet mix)",
            pin_types: &[PinType::Audio, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::AudioDelay {
                        delay_ms: 280.0,
                        feedback: 0.38,
                        mix: 0.30,
                    },
                    "Delay",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "audio_scope",
            name: "Oscilloscope",
            category: Category::Audio,
            summary: "Live zero-crossing triggered waveform viewer (panel-ready)",
            pin_types: &[PinType::Audio],
            builder: |pos| make_node(NodeKind::AudioScope, "Oscilloscope", pos),
        },
        CatalogItem {
            id: "audio_spectrum",
            name: "FFT Spectrum",
            category: Category::Audio,
            summary: "Real-time 512-pt Hann FFT frequency spectrum analyzer",
            pin_types: &[PinType::Audio],
            builder: |pos| make_node(NodeKind::AudioSpectrum, "Spectrum FFT", pos),
        },
        CatalogItem {
            id: "audio_in",
            name: "Audio In (Mic/Line)",
            category: Category::Audio,
            summary: "Live microphone / line input into Blue audio stream",
            pin_types: &[PinType::Audio, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::AudioIn {
                        gain: 1.0,
                        enabled: false,
                    },
                    "Audio In",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "audio_out",
            name: "Audio Out",
            category: Category::Audio,
            summary: "Real-time stereo speaker output with peak meter & mute",
            pin_types: &[PinType::Audio, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::AudioOut {
                        gain: 0.22,
                        muted: false,
                    },
                    "Audio Out",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "midi_keyboard",
            name: "MIDI / PC Keyboard",
            category: Category::Audio,
            summary: "Clickable piano + laptop keys (A..K, W/E/T/Y/U, Z/X oct) -> Red MIDI",
            pin_types: &[PinType::Midi, PinType::Bool, PinType::Int],
            builder: |pos| {
                make_node(
                    NodeKind::MidiKeyboard {
                        octave: 4,
                        pc_keys_enabled: true,
                        held_notes: Vec::new(),
                        last_note: None,
                    },
                    "MIDI Keyboard",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "poly_osc",
            name: "Poly Oscillator (8v)",
            category: Category::Audio,
            summary: "8-voice polyphonic oscillator (Red MIDI -> White Poly)",
            pin_types: &[PinType::Midi, PinType::Poly, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::PolyOsc {
                        waveform: OscWave::Saw,
                        semitones: 0.0,
                        detune_cents: 0.0,
                        gain: 0.45,
                    },
                    "Poly Osc",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "poly_filter",
            name: "Poly SVF Filter (8v)",
            category: Category::Audio,
            summary: "Per-voice 8v resonant LP/BP/HP filter (White Poly)",
            pin_types: &[PinType::Poly, PinType::Float, PinType::Midi],
            builder: |pos| {
                make_node(
                    NodeKind::PolyFilter {
                        mode: FilterMode::LowPass,
                        cutoff_hz: 1600.0,
                        resonance: 0.42,
                        env_amt_hz: 1400.0,
                    },
                    "Poly Filter",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "poly_adsr",
            name: "Poly ADSR / VCA (8v)",
            category: Category::Audio,
            summary: "8-voice Attack/Decay/Sustain/Release envelope & VCA with live curve",
            pin_types: &[PinType::Poly, PinType::Midi, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::PolyAdsr {
                        attack_ms: 14.0,
                        decay_ms: 220.0,
                        sustain: 0.65,
                        release_ms: 360.0,
                    },
                    "Poly ADSR",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "poly_combiner",
            name: "Poly Combiner (W->B)",
            category: Category::Audio,
            summary: "Sums 8-voice White Poly stream into Blue Mono audio",
            pin_types: &[PinType::Poly, PinType::Audio],
            builder: |pos| make_node(NodeKind::PolyCombiner { gain: 0.35 }, "Combiner", pos),
        },
        CatalogItem {
            id: "step_sequencer",
            name: "64-Step Sequencer",
            category: Category::Audio,
            summary: "Multi-bar 16/32/64-step synth sequencer (4 bars, merges live MIDI in)",
            pin_types: &[PinType::Midi, PinType::Float, PinType::Bool, PinType::Trigger],
            builder: |pos| {
                let (step_count, steps_active, steps_note, steps_accent) = make_seq_buffers(
                    64,
                    &[
                        true, false, true, true, false, true, false, true,
                        true, false, true, false, true, true, false, true,
                    ],
                    &[
                        48, 48, 60, 51, 48, 55, 48, 58, 48, 48, 55, 51, 60, 58, 55, 51,
                        48, 48, 60, 51, 48, 55, 48, 58, 48, 48, 56, 55, 60, 58, 55, 51,
                        44, 44, 56, 48, 44, 51, 44, 55, 46, 46, 58, 50, 58, 55, 53, 50,
                        48, 48, 60, 51, 48, 55, 58, 60, 58, 55, 53, 51, 55, 53, 51, 48,
                    ],
                );
                make_node(
                    NodeKind::StepSequencer {
                        bpm: 124.0,
                        playing: false,
                        gate_ratio: 0.62,
                        step_count,
                        steps_active,
                        steps_note,
                        steps_accent,
                        view_page: 0,
                        current_step: 0,
                        accum_ms: 0.0,
                        step_trig_seq: 0,
                        held_notes: Vec::new(),
                    },
                    "64-Step Seq",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "midi_arp",
            name: "Arpeggiator",
            category: Category::Audio,
            summary: "Turns held chords into rhythmic Up/Down/Random patterns",
            pin_types: &[PinType::Midi, PinType::Float, PinType::Bool],
            builder: |pos| {
                make_node(
                    NodeKind::MidiArp {
                        mode: ArpMode::Up,
                        bpm: 124.0,
                        rate_div: 4,
                        octaves: 2,
                        enabled: true,
                        accum_ms: 0.0,
                        step_idx: 0,
                        held_notes: Vec::new(),
                    },
                    "Arpeggiator",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "audio_drive",
            name: "Analog Drive / Fold",
            category: Category::Audio,
            summary: "Soft / Tube / Hard / Wavefold saturation FX",
            pin_types: &[PinType::Audio, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::AudioDrive {
                        mode: DriveMode::Tube,
                        drive: 2.8,
                        mix: 0.55,
                    },
                    "Drive",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "audio_chorus",
            name: "BBD Chorus",
            category: Category::Audio,
            summary: "Modulated analog-style chorus / flanger",
            pin_types: &[PinType::Audio, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::AudioChorus {
                        rate_hz: 0.75,
                        depth_ms: 3.5,
                        mix: 0.35,
                    },
                    "Chorus",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "audio_reverb",
            name: "Schroeder Reverb",
            category: Category::Audio,
            summary: "Lush algorithmic room/hall reverb",
            pin_types: &[PinType::Audio, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::AudioReverb {
                        room_size: 0.78,
                        damping: 0.42,
                        mix: 0.28,
                    },
                    "Reverb",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "dsp_code_card",
            name: "DSP Code Card",
            category: Category::Code,
            summary: "Per-sample zero-alloc real-time DSP math card (48 kHz)",
            pin_types: &[PinType::Audio, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::DspCodeCard {
                        code: "// Per-sample 48 kHz DSP (in1, in2, p1, p2, s0..s3, out)\nd = 1.0 + p1 * 5.0\nout = tanh(in1 * d) / tanh(d)\n".into(),
                        enabled: true,
                        last_error: None,
                    },
                    "DSP Code",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "preset_manager",
            name: "Preset Manager )))",
            category: Category::Flow,
            summary: "Wireless preset bank: snapshots & recalls every control in module",
            pin_types: &[PinType::Int],
            builder: |pos| {
                make_node(
                    NodeKind::PresetManager {
                        presets: Vec::new(),
                        current: 0,
                    },
                    "Presets )))",
                    pos,
                )
            },
        },
        // ── Maths ──
        CatalogItem {
            id: "add",
            name: "Add",
            category: Category::Maths,
            summary: "a + b",
            pin_types: &[PinType::Float],
            builder: |pos| make_node(NodeKind::Add, "Add", pos),
        },
        CatalogItem {
            id: "sub",
            name: "Subtract",
            category: Category::Maths,
            summary: "a - b",
            pin_types: &[PinType::Float],
            builder: |pos| make_node(NodeKind::Sub, "Sub", pos),
        },
        CatalogItem {
            id: "mul",
            name: "Multiply",
            category: Category::Maths,
            summary: "a * b",
            pin_types: &[PinType::Float],
            builder: |pos| make_node(NodeKind::Mul, "Mul", pos),
        },
        CatalogItem {
            id: "div",
            name: "Divide",
            category: Category::Maths,
            summary: "Safe a / b (0 when b == 0)",
            pin_types: &[PinType::Float],
            builder: |pos| make_node(NodeKind::Div, "Div", pos),
        },
        CatalogItem {
            id: "abs",
            name: "Abs",
            category: Category::Maths,
            summary: "|x|",
            pin_types: &[PinType::Float],
            builder: |pos| make_node(NodeKind::Abs, "Abs", pos),
        },
        CatalogItem {
            id: "clamp",
            name: "Clamp",
            category: Category::Maths,
            summary: "Clamp value into [min, max]",
            pin_types: &[PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::Clamp {
                        min: 0.0,
                        max: 100.0,
                    },
                    "Clamp",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "map_range",
            name: "Map Range",
            category: Category::Maths,
            summary: "Linearly rescale [in_min..in_max] to [out_min..out_max]",
            pin_types: &[PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::MapRange {
                        in_min: 0.0,
                        in_max: 1.0,
                        out_min: -45.0,
                        out_max: 45.0,
                    },
                    "Map Range",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "format",
            name: "Format String",
            category: Category::Maths,
            summary: "Substitute {} with incoming value",
            pin_types: &[PinType::String, PinType::Any],
            builder: |pos| {
                make_node(
                    NodeKind::Format {
                        template: "{:.1} deg".into(),
                    },
                    "Format",
                    pos,
                )
            },
        },
        // ── Flow ──
        CatalogItem {
            id: "pulser",
            name: "Pulser (Timer)",
            category: Category::Flow,
            summary: "Periodic trigger generator (configurable ms)",
            pin_types: &[PinType::Trigger, PinType::Bool, PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::Pulser {
                        interval_ms: 250.0,
                        enabled: true,
                        accum_ms: 0.0,
                        pulse_count: 0,
                        blink_ms: 0.0,
                    },
                    "Pulser",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "trigger_counter",
            name: "Trigger Counter",
            category: Category::Flow,
            summary: "Counts incoming trigger pulses with inline Reset",
            pin_types: &[PinType::Trigger, PinType::Int],
            builder: |pos| {
                make_node(
                    NodeKind::TriggerCounter {
                        count: 0,
                        last_trig: 0,
                    },
                    "Scan Counter",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "selector",
            name: "Selector (Mux)",
            category: Category::Flow,
            summary: "Routes in0 / in1 / in2 based on integer index",
            pin_types: &[PinType::Int, PinType::Any],
            builder: |pos| make_node(NodeKind::Selector, "Selector", pos),
        },
        CatalogItem {
            id: "wireless_send",
            name: "Wireless Send",
            category: Category::Flow,
            summary: "Broadcasts value to matching Wireless Recv channel",
            pin_types: &[PinType::Any],
            builder: |pos| {
                make_node(
                    NodeKind::WirelessSend {
                        channel: "bus_a".into(),
                    },
                    "Send )))",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "wireless_recv",
            name: "Wireless Recv",
            category: Category::Flow,
            summary: "Receives value from matching Wireless Send channel",
            pin_types: &[PinType::Any],
            builder: |pos| {
                make_node(
                    NodeKind::WirelessRecv {
                        channel: "bus_a".into(),
                    },
                    "((( Recv",
                    pos,
                )
            },
        },
        // ── Code ──
        CatalogItem {
            id: "lua_card",
            name: "Lua 5.4 Card",
            category: Category::Code,
            summary: "Live inline Lua script + optional View vector drawing",
            pin_types: &[PinType::Any, PinType::View],
            builder: |pos| {
                make_node(
                    NodeKind::LuaCard {
                        code: "local x = tonumber(inp[1]) or 0\nwatch(\"pct\", string.format(\"%.1f%%\", x * 100))\nout[1] = x * 100\n\nfunction draw(v)\n  v:clear(\"#101824\")\n  v:round_rect(12, 12, 196, 176, 8, \"#1e334a\", false, 2)\n  v:text(110, 96, string.format(\"%.1f\", x * 100), 28, \"#4ce08a\", true)\nend\n".into(),
                        enabled: true,
                        in_count: 2,
                        out_count: 1,
                        has_view: true,
                        last_error: None,
                        watches: Vec::new(),
                    },
                    "Lua Card",
                    pos,
                )
            },
        },
        // ── Module ──
        CatalogItem {
            id: "submodule",
            name: "Sub-Module",
            category: Category::Module,
            summary: "Nested schematic container (double-click to enter)",
            pin_types: &[PinType::Any],
            builder: |pos| {
                let mut m = Module::new("Module");
                let mi = m.add_node(make_node(
                    NodeKind::ModuleIn {
                        port_name: "in".into(),
                        ty: PinType::Float,
                    },
                    "In",
                    Vec2::new(60.0, 140.0),
                ));
                let mo = m.add_node(make_node(
                    NodeKind::ModuleOut {
                        port_name: "out".into(),
                        ty: PinType::Float,
                    },
                    "Out",
                    Vec2::new(380.0, 140.0),
                ));
                let _ = m.connect(mi, 0, mo, 0);
                make_node(NodeKind::SubModule { module: Box::new(m) }, "Sub-Module", pos)
            },
        },
        CatalogItem {
            id: "mod_in",
            name: "Module Input",
            category: Category::Module,
            summary: "Exposes an input pin on the enclosing Sub-Module",
            pin_types: &[PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::ModuleIn {
                        port_name: "in".into(),
                        ty: PinType::Float,
                    },
                    "Module In",
                    pos,
                )
            },
        },
        CatalogItem {
            id: "mod_out",
            name: "Module Output",
            category: Category::Module,
            summary: "Exposes an output pin on the enclosing Sub-Module",
            pin_types: &[PinType::Float],
            builder: |pos| {
                make_node(
                    NodeKind::ModuleOut {
                        port_name: "out".into(),
                        ty: PinType::Float,
                    },
                    "Module Out",
                    pos,
                )
            },
        },
        // ── Debug (Live inline probes) ──
        CatalogItem {
            id: "watch_float",
            name: "Float Probe",
            category: Category::Debug,
            summary: "Live inline float readout + pass-through",
            pin_types: &[PinType::Float],
            builder: |pos| make_node(NodeKind::WatchFloat, "Float", pos),
        },
        CatalogItem {
            id: "watch_int",
            name: "Int Probe",
            category: Category::Debug,
            summary: "Live inline integer readout + pass-through",
            pin_types: &[PinType::Int],
            builder: |pos| make_node(NodeKind::WatchInt, "Int", pos),
        },
        CatalogItem {
            id: "watch_string",
            name: "String / Hex Probe",
            category: Category::Debug,
            summary: "Live inline string/hex frame readout + pass-through",
            pin_types: &[PinType::String],
            builder: |pos| make_node(NodeKind::WatchString, "String", pos),
        },
        CatalogItem {
            id: "watch_bool",
            name: "Bool Probe",
            category: Category::Debug,
            summary: "Live inline True/False readout + pass-through",
            pin_types: &[PinType::Bool],
            builder: |pos| make_node(NodeKind::WatchBool, "Bool", pos),
        },
    ];
    ITEMS
}
