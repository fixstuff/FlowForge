use std::collections::{HashMap, VecDeque};
use std::f32::consts::{PI, TAU};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use serde::{Deserialize, Serialize};

use crate::dsp_code::{compile_dsp_code, CompiledDspProgram};
use crate::graph::{Module, NodeId, NodeKind, Schematic};
use crate::rt_sync::{RtMidiEvent, RtSyncBus, RtSyncStatus};
use crate::types::PinType;

pub const SCOPE_LEN: usize = 256;
pub const FFT_SIZE: usize = 512;
pub const SPECTRUM_BINS: usize = 48;
pub const POLY_VOICES: usize = 8;
const MAX_DELAY_SAMPLES: usize = 96_000; // 2 seconds at 48 kHz
const MIC_RING_CAP: usize = 8192;
const MAX_RECORD_SAMPLES: usize = 48_000 * 300; // up to 5 minutes stereo (~115 MB cap)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OscWave {
    Sine,
    Saw,
    Square,
    Triangle,
}

impl OscWave {
    pub const ALL: &'static [OscWave] = &[
        OscWave::Sine,
        OscWave::Saw,
        OscWave::Square,
        OscWave::Triangle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OscWave::Sine => "Sine",
            OscWave::Saw => "Saw",
            OscWave::Square => "Square",
            OscWave::Triangle => "Tri",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FilterMode {
    LowPass,
    BandPass,
    HighPass,
}

impl FilterMode {
    pub const ALL: &'static [FilterMode] = &[
        FilterMode::LowPass,
        FilterMode::BandPass,
        FilterMode::HighPass,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FilterMode::LowPass => "LP",
            FilterMode::BandPass => "BP",
            FilterMode::HighPass => "HP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriveMode {
    Soft,
    Tube,
    Hard,
    Fold,
}

impl DriveMode {
    pub const ALL: &'static [DriveMode] = &[
        DriveMode::Soft,
        DriveMode::Tube,
        DriveMode::Hard,
        DriveMode::Fold,
    ];
    pub fn label(self) -> &'static str {
        match self {
            DriveMode::Soft => "Soft",
            DriveMode::Tube => "Tube",
            DriveMode::Hard => "Hard",
            DriveMode::Fold => "Fold",
        }
    }
}

/// Telemetry pushed back from the real-time audio thread to the UI thread.
#[derive(Debug, Clone, Default)]
pub struct AudioTelemetry {
    pub device_name: String,
    pub input_device_name: String,
    pub sample_rate: u32,
    pub active: bool,
    pub input_active: bool,
    pub scopes: HashMap<NodeId, Vec<f32>>,
    pub spectra: HashMap<NodeId, Vec<f32>>,
    pub peaks: HashMap<NodeId, (f32, f32)>,
    pub input_peaks: HashMap<NodeId, f32>,
    pub active_voices: HashMap<NodeId, usize>,
    pub recording: bool,
    pub playing_back: bool,
    pub recorded_secs: f32,
    pub playback_secs: f32,
}

/// Flat compiled DSP instruction for one Blue/White/Red audio node.
#[derive(Debug, Clone)]
struct CompiledDspNode {
    id: NodeId,
    op: DspOp,
    /// Mono buffer input indices (None = silent 0.0).
    in_mono: [Option<usize>; 4],
    /// Poly buffer input indices (None = silent 8x 0.0).
    in_poly: [Option<usize>; 2],
    /// Connected MIDI source node ID (for PolyOsc / PolyAdsr / PolyFilter).
    midi_src: Option<NodeId>,
    /// Output mono buffer index (if mono-producing).
    out_mono: Option<usize>,
    /// Output poly buffer index (if poly-producing).
    out_poly: Option<usize>,
}

#[derive(Debug, Clone)]
enum DspOp {
    // Mono (Blue)
    Osc {
        wave: OscWave,
        freq: f32,
        gain: f32,
    },
    Lfo {
        wave: OscWave,
        rate_hz: f32,
        depth: f32,
        offset: f32,
    },
    Filter {
        mode: FilterMode,
        cutoff_hz: f32,
        resonance: f32,
    },
    Gain {
        gain: f32,
    },
    Mixer,
    Delay {
        delay_ms: f32,
        feedback: f32,
        mix: f32,
    },
    Scope,
    Spectrum,
    AudioIn {
        gain: f32,
        enabled: bool,
    },
    Out {
        gain: f32,
        muted: bool,
    },
    // MIDI (Red) & Poly (White)
    MidiKeyboard {
        held_notes: Vec<u8>,
    },
    PolyOsc {
        wave: OscWave,
        semitones: f32,
        detune_cents: f32,
        gain: f32,
    },
    PolyFilter {
        mode: FilterMode,
        cutoff_hz: f32,
        resonance: f32,
        env_amt_hz: f32,
    },
    PolyAdsr {
        attack_ms: f32,
        decay_ms: f32,
        sustain: f32,
        release_ms: f32,
    },
    PolyCombiner {
        gain: f32,
    },
    Drive {
        mode: DriveMode,
        drive: f32,
        mix: f32,
    },
    Chorus {
        rate_hz: f32,
        depth_ms: f32,
        mix: f32,
    },
    Reverb {
        room_size: f32,
        damping: f32,
        mix: f32,
    },
    DspCode {
        program: CompiledDspProgram,
        p1: f32,
        p2: f32,
        enabled: bool,
    },
}

#[derive(Debug, Clone, Default)]
struct AudioGraphSnapshot {
    nodes: Vec<CompiledDspNode>,
    mono_buf_count: usize,
    poly_buf_count: usize,
}

#[derive(Debug, Clone, Copy, Default)]
struct VoiceSlot {
    note: u8,
    gate: bool,
    active: bool,
    age: u64,
    // Simple auxiliary envelope (0..1) for voice stealing & filter modulation
    env: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum AdsrStage {
    #[default]
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Debug, Clone, Copy, Default)]
struct AdsrVoice {
    stage: AdsrStage,
    level: f32,
    prev_gate: bool,
}

struct DspNodeState {
    // Mono state
    phase: f32,
    ic1eq: f32,
    ic2eq: f32,
    smooth_a: f32,
    smooth_b: f32,
    smooth_init: bool,
    delay_buf: Vec<f32>,
    delay_pos: usize,
    scope_ring: Vec<f32>,
    scope_pos: usize,
    fft_ring: Vec<f32>,
    fft_pos: usize,
    spectrum_smooth: Vec<f32>,

    // Poly 8-voice state
    voices: [VoiceSlot; POLY_VOICES],
    voice_clock: u64,
    prev_held: Vec<u8>,
    poly_phase: [f32; POLY_VOICES],
    poly_ic1: [f32; POLY_VOICES],
    poly_ic2: [f32; POLY_VOICES],
    adsr: [AdsrVoice; POLY_VOICES],

    // FX & DSP Code state
    chorus_buf: Vec<f32>,
    chorus_pos: usize,
    rev_combs: [Vec<f32>; 4],
    rev_comb_pos: [usize; 4],
    rev_comb_lp: [f32; 4],
    rev_aps: [Vec<f32>; 2],
    rev_ap_pos: [usize; 2],
    dsp_regs: [f32; 4],
    dsp_time: f32,
}

impl Default for DspNodeState {
    fn default() -> Self {
        Self {
            phase: 0.0,
            ic1eq: 0.0,
            ic2eq: 0.0,
            smooth_a: 0.0,
            smooth_b: 0.0,
            smooth_init: false,
            delay_buf: Vec::new(),
            delay_pos: 0,
            scope_ring: Vec::new(),
            scope_pos: 0,
            fft_ring: Vec::new(),
            fft_pos: 0,
            spectrum_smooth: vec![0.0; SPECTRUM_BINS],
            voices: [VoiceSlot::default(); POLY_VOICES],
            voice_clock: 0,
            prev_held: Vec::new(),
            poly_phase: [0.0; POLY_VOICES],
            poly_ic1: [0.0; POLY_VOICES],
            poly_ic2: [0.0; POLY_VOICES],
            adsr: [AdsrVoice::default(); POLY_VOICES],
            chorus_buf: Vec::new(),
            chorus_pos: 0,
            rev_combs: Default::default(),
            rev_comb_pos: [0; 4],
            rev_comb_lp: [0.0; 4],
            rev_aps: Default::default(),
            rev_ap_pos: [0; 2],
            dsp_regs: [0.0; 4],
            dsp_time: 0.0,
        }
    }
}

/// Lock-free-ish circular buffer for live microphone/line input into the DSP callback.
struct MicRing {
    buf: Vec<f32>,
    read_pos: usize,
    write_pos: usize,
}

impl MicRing {
    fn new(cap: usize) -> Self {
        Self {
            buf: vec![0.0; cap],
            read_pos: 0,
            write_pos: 0,
        }
    }

    fn push_slice(&mut self, samples: &[f32]) {
        let cap = self.buf.len();
        for &s in samples {
            self.buf[self.write_pos] = s;
            self.write_pos = (self.write_pos + 1) % cap;
            if self.write_pos == self.read_pos {
                self.read_pos = (self.read_pos + 1) % cap;
            }
        }
    }

    fn pop_into(&mut self, out: &mut [f32]) {
        let cap = self.buf.len();
        for slot in out.iter_mut() {
            if self.read_pos != self.write_pos {
                *slot = self.buf[self.read_pos];
                self.read_pos = (self.read_pos + 1) % cap;
            } else {
                *slot = 0.0;
            }
        }
    }
}

struct AudioProcessor {
    sample_rate: f32,
    snapshot: AudioGraphSnapshot,
    states: HashMap<NodeId, DspNodeState>,
    mono_bufs: Vec<Vec<f32>>,
    poly_bufs: Vec<[Vec<f32>; POLY_VOICES]>,
    mic_scratch: Vec<f32>,
    /// Sub-millisecond real-time MIDI notes injected directly on the audio thread (UDP / SHM).
    rt_held_notes: Vec<u8>,
    /// Sub-millisecond real-time CC overrides applied directly on the audio thread.
    rt_cc_cutoff: Option<f32>,
    rt_cc_reso: Option<f32>,
    rt_cc_drive: Option<f32>,
    rt_cc_reverb: Option<f32>,
    merged_notes_scratch: Vec<u8>,
}

impl AudioProcessor {
    fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            snapshot: AudioGraphSnapshot::default(),
            states: HashMap::new(),
            mono_bufs: Vec::new(),
            poly_bufs: Vec::new(),
            mic_scratch: Vec::new(),
            rt_held_notes: Vec::with_capacity(16),
            rt_cc_cutoff: None,
            rt_cc_reso: None,
            rt_cc_drive: None,
            rt_cc_reverb: None,
            merged_notes_scratch: Vec::with_capacity(24),
        }
    }

    fn apply_rt_midi_events(&mut self, events: &[RtMidiEvent]) {
        for &ev in events {
            match ev {
                RtMidiEvent::NoteOn { note, .. } => {
                    if !self.rt_held_notes.contains(&note) {
                        self.rt_held_notes.push(note);
                    }
                }
                RtMidiEvent::NoteOff { note, .. } => {
                    self.rt_held_notes.retain(|&n| n != note);
                }
                RtMidiEvent::AllNotesOff => {
                    self.rt_held_notes.clear();
                }
                RtMidiEvent::ControlChange { cc, value, .. } => {
                    let norm = (value as f32 / 127.0).clamp(0.0, 1.0);
                    match cc {
                        74 => self.rt_cc_cutoff = Some(80.0 + norm * 11_920.0),
                        71 => self.rt_cc_reso = Some(norm * 0.92),
                        94 => self.rt_cc_drive = Some(1.0 + norm * 15.0),
                        91 => self.rt_cc_reverb = Some(norm),
                        _ => {}
                    }
                }
                RtMidiEvent::ClockStart | RtMidiEvent::ClockStop => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn process_block(
        &mut self,
        out_l: &mut [f32],
        out_r: &mut [f32],
        mic_ring: Option<&Mutex<MicRing>>,
        scopes_out: &mut HashMap<NodeId, Vec<f32>>,
        spectra_out: &mut HashMap<NodeId, Vec<f32>>,
        peaks_out: &mut HashMap<NodeId, (f32, f32)>,
        in_peaks_out: &mut HashMap<NodeId, f32>,
        voices_out: &mut HashMap<NodeId, usize>,
        emit_telemetry: bool,
    ) {
        let frames = out_l.len();
        out_l.fill(0.0);
        out_r.fill(0.0);

        if self.snapshot.nodes.is_empty() {
            return;
        }

        if self.mono_bufs.len() < self.snapshot.mono_buf_count {
            self.mono_bufs
                .resize_with(self.snapshot.mono_buf_count, || vec![0.0; frames]);
        }
        for b in &mut self.mono_bufs[..self.snapshot.mono_buf_count] {
            if b.len() < frames {
                b.resize(frames, 0.0);
            }
            b[..frames].fill(0.0);
        }

        if self.poly_bufs.len() < self.snapshot.poly_buf_count {
            self.poly_bufs.resize_with(self.snapshot.poly_buf_count, || {
                std::array::from_fn(|_| vec![0.0; frames])
            });
        }
        for pb in &mut self.poly_bufs[..self.snapshot.poly_buf_count] {
            for v in pb.iter_mut() {
                if v.len() < frames {
                    v.resize(frames, 0.0);
                }
                v[..frames].fill(0.0);
            }
        }

        // Snapshot latest MIDI voice tables produced during this block so downstream Poly nodes can read them.
        let mut midi_voice_tables: HashMap<NodeId, [VoiceSlot; POLY_VOICES]> = HashMap::new();

        let sr = self.sample_rate.max(8000.0);
        let inv_sr = 1.0 / sr;

        for node in &self.snapshot.nodes {
            let st = self.states.entry(node.id).or_default();

            match &node.op {
                DspOp::MidiKeyboard { held_notes } => {
                    // Merge UI/Sequencer held_notes with sub-ms audio-thread UDP/SHM MIDI notes!
                    self.merged_notes_scratch.clear();
                    self.merged_notes_scratch.extend_from_slice(held_notes);
                    for &rn in &self.rt_held_notes {
                        if !self.merged_notes_scratch.contains(&rn) {
                            self.merged_notes_scratch.push(rn);
                        }
                    }
                    let merged = &self.merged_notes_scratch;

                    // Diff merged held notes against previous block to allocate/release 8 polyphonic voices!
                    for &n in &st.prev_held {
                        if !merged.contains(&n) {
                            for v in &mut st.voices {
                                if v.active && v.note == n && v.gate {
                                    v.gate = false;
                                }
                            }
                        }
                    }
                    for &n in merged {
                        if !st.prev_held.contains(&n) {
                            // Reuse same note if already active, else pick idle or oldest voice.
                            let slot_idx = st
                                .voices
                                .iter()
                                .position(|v| v.active && v.note == n)
                                .or_else(|| st.voices.iter().position(|v| !v.active))
                                .or_else(|| {
                                    st.voices
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, v)| !v.gate)
                                        .min_by_key(|(_, v)| v.age)
                                        .map(|(i, _)| i)
                                })
                                .unwrap_or_else(|| {
                                    st.voices
                                        .iter()
                                        .enumerate()
                                        .min_by_key(|(_, v)| v.age)
                                        .map(|(i, _)| i)
                                        .unwrap_or(0)
                                });
                            st.voice_clock += 1;
                            st.voices[slot_idx] = VoiceSlot {
                                note: n,
                                gate: true,
                                active: true,
                                age: st.voice_clock,
                                env: 0.0,
                            };
                        }
                    }
                    st.prev_held.clone_from(merged);

                    // Update auxiliary voice env (gives smooth filter modulation & automatic idle cleanup).
                    let block_dt = frames as f32 * inv_sr;
                    for v in &mut st.voices {
                        if v.gate {
                            v.env = (v.env + block_dt / 0.015).min(1.0);
                        } else if v.active {
                            v.env = (v.env - block_dt / 1.8).max(0.0);
                            if v.env <= 0.0005 {
                                v.active = false;
                            }
                        }
                    }

                    midi_voice_tables.insert(node.id, st.voices);
                }

                DspOp::PolyOsc {
                    wave,
                    semitones,
                    detune_cents,
                    gain,
                } => {
                    let Some(out_p) = node.out_poly else { continue };
                    let voices = node
                        .midi_src
                        .and_then(|mid| midi_voice_tables.get(&mid).copied())
                        .unwrap_or_default();
                    let shift = *semitones + *detune_cents / 100.0;
                    for (vi, v) in voices.iter().enumerate() {
                        if !v.active {
                            continue;
                        }
                        let freq = midi_to_hz(v.note as f32 + shift).clamp(15.0, sr * 0.44);
                        let inc = freq * inv_sr;
                        let mut ph = st.poly_phase[vi];
                        let buf = &mut self.poly_bufs[out_p][vi];
                        for s in buf.iter_mut().take(frames) {
                            ph = (ph + inc).fract();
                            *s = eval_wave(*wave, ph) * *gain;
                        }
                        st.poly_phase[vi] = ph;
                    }
                }

                DspOp::PolyFilter {
                    mode,
                    cutoff_hz,
                    resonance,
                    env_amt_hz,
                } => {
                    let Some(out_p) = node.out_poly else { continue };
                    let Some(in_p) = node.in_poly[0] else { continue };
                    let voices = node
                        .midi_src
                        .and_then(|mid| midi_voice_tables.get(&mid).copied())
                        .unwrap_or_default();
                    let eff_cutoff = self.rt_cc_cutoff.unwrap_or(*cutoff_hz);
                    let eff_reso = self.rt_cc_reso.unwrap_or(*resonance);
                    let q = (0.5 + eff_reso.clamp(0.0, 0.95) * 14.0).max(0.5);
                    let k = 1.0 / q;

                    for vi in 0..POLY_VOICES {
                        let env_mod = if voices[vi].active {
                            voices[vi].env * *env_amt_hz
                        } else {
                            0.0
                        };
                        let fc = (eff_cutoff + env_mod).clamp(30.0, sr * 0.42);
                        let g = (PI * fc * inv_sr).tan();
                        let a1 = 1.0 / (1.0 + g * (g + k));
                        let a2 = g * a1;
                        let a3 = g * a2;
                        let mut ic1 = st.poly_ic1[vi];
                        let mut ic2 = st.poly_ic2[vi];
                        for i in 0..frames {
                            let x = self.poly_bufs[in_p][vi][i];
                            let v3 = x - ic2;
                            let v1 = a1 * ic1 + a2 * v3;
                            let v2 = ic2 + a2 * ic1 + a3 * v3;
                            ic1 = 2.0 * v1 - ic1;
                            ic2 = 2.0 * v2 - ic2;
                            let y = match mode {
                                FilterMode::LowPass => v2,
                                FilterMode::BandPass => v1,
                                FilterMode::HighPass => x - k * v1 - v2,
                            };
                            self.poly_bufs[out_p][vi][i] = y.clamp(-4.0, 4.0);
                        }
                        st.poly_ic1[vi] = ic1;
                        st.poly_ic2[vi] = ic2;
                    }
                }

                DspOp::PolyAdsr {
                    attack_ms,
                    decay_ms,
                    sustain,
                    release_ms,
                } => {
                    let Some(out_p) = node.out_poly else { continue };
                    let Some(in_p) = node.in_poly[0] else { continue };
                    let voices = node
                        .midi_src
                        .and_then(|mid| midi_voice_tables.get(&mid).copied())
                        .unwrap_or_default();

                    let atk_step = 1.0 / ((attack_ms.max(1.0) * 0.001) * sr);
                    let dec_step = 1.0 / ((decay_ms.max(2.0) * 0.001) * sr);
                    let rel_step = 1.0 / ((release_ms.max(2.0) * 0.001) * sr);
                    let sus = sustain.clamp(0.0, 1.0);

                    for vi in 0..POLY_VOICES {
                        let gate = voices[vi].gate;
                        let av = &mut st.adsr[vi];
                        if gate && !av.prev_gate {
                            av.stage = AdsrStage::Attack;
                        } else if !gate && av.prev_gate && av.stage != AdsrStage::Idle {
                            av.stage = AdsrStage::Release;
                        }
                        av.prev_gate = gate;

                        for i in 0..frames {
                            match av.stage {
                                AdsrStage::Idle => av.level = 0.0,
                                AdsrStage::Attack => {
                                    av.level += atk_step;
                                    if av.level >= 1.0 {
                                        av.level = 1.0;
                                        av.stage = AdsrStage::Decay;
                                    }
                                }
                                AdsrStage::Decay => {
                                    av.level -= (1.0 - sus).max(0.001) * dec_step;
                                    if av.level <= sus {
                                        av.level = sus;
                                        av.stage = AdsrStage::Sustain;
                                    }
                                }
                                AdsrStage::Sustain => {
                                    av.level = sus;
                                }
                                AdsrStage::Release => {
                                    av.level -= av.level.max(0.05) * rel_step * 2.5;
                                    if av.level <= 0.0005 {
                                        av.level = 0.0;
                                        av.stage = AdsrStage::Idle;
                                    }
                                }
                            }
                            let x = self.poly_bufs[in_p][vi][i];
                            self.poly_bufs[out_p][vi][i] = x * av.level;
                        }
                    }
                }

                DspOp::PolyCombiner { gain } => {
                    let Some(out_m) = node.out_mono else { continue };
                    let mut sounding_voices = 0usize;
                    for vi in 0..POLY_VOICES {
                        let mut voice_pk = 0.0f32;
                        for p_in in node.in_poly.iter().flatten() {
                            for i in 0..frames {
                                let s = self.poly_bufs[*p_in][vi][i] * *gain;
                                self.mono_bufs[out_m][i] += s;
                                voice_pk = voice_pk.max(s.abs());
                            }
                        }
                        if voice_pk > 0.001 {
                            sounding_voices += 1;
                        }
                    }
                    if emit_telemetry {
                        voices_out.insert(node.id, sounding_voices);
                    }
                }

                DspOp::Drive { mode, drive, mix } => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let in_idx = node.in_mono[0];
                    let drv = self.rt_cc_drive.unwrap_or(*drive).clamp(1.0, 24.0);
                    let wet = mix.clamp(0.0, 1.0);
                    let dry = 1.0 - wet;
                    for i in 0..frames {
                        let x = in_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                        let g = x * drv;
                        let shaped = match mode {
                            DriveMode::Soft => g.tanh(),
                            DriveMode::Tube => {
                                // Asymmetric even-harmonic tube warmth
                                if g >= 0.0 {
                                    (g * 1.15).tanh()
                                } else {
                                    (g * 0.85).tanh() * 0.92
                                }
                            }
                            DriveMode::Hard => g.clamp(-0.85, 0.85) / 0.85,
                            DriveMode::Fold => (g * 1.5).sin(),
                        };
                        self.mono_bufs[out_idx][i] = x * dry + shaped * wet;
                    }
                }

                DspOp::Chorus {
                    rate_hz,
                    depth_ms,
                    mix,
                } => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let in_idx = node.in_mono[0];
                    let cap = 4096usize;
                    if st.chorus_buf.len() != cap {
                        st.chorus_buf.resize(cap, 0.0);
                        st.chorus_pos = 0;
                    }
                    let rate = rate_hz.clamp(0.05, 8.0);
                    let base_d = 0.012 * sr; // 12 ms center
                    let depth_s = depth_ms.clamp(0.3, 18.0) * 0.001 * sr;
                    let wet = mix.clamp(0.0, 1.0);
                    let dry = 1.0 - wet * 0.5;
                    for i in 0..frames {
                        let x = in_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                        st.chorus_buf[st.chorus_pos] = x;
                        st.phase = (st.phase + rate * inv_sr).fract();
                        let lfo = (st.phase * TAU).sin();
                        let delay_f = (base_d + lfo * depth_s).clamp(2.0, (cap - 4) as f32);
                        let d_int = delay_f.floor() as usize;
                        let frac = delay_f - d_int as f32;
                        let r0 = (st.chorus_pos + cap - d_int) % cap;
                        let r1 = (st.chorus_pos + cap - d_int - 1) % cap;
                        let delayed = st.chorus_buf[r0] * (1.0 - frac) + st.chorus_buf[r1] * frac;
                        st.chorus_pos = (st.chorus_pos + 1) % cap;
                        self.mono_bufs[out_idx][i] = x * dry + delayed * wet;
                    }
                }

                DspOp::Reverb {
                    room_size,
                    damping,
                    mix,
                } => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let in_idx = node.in_mono[0];
                    // Prime comb & allpass lengths scaled from 44.1 kHz to current sr
                    let scale = sr / 44_100.0;
                    let comb_lens = [
                        (1557.0 * scale) as usize,
                        (1617.0 * scale) as usize,
                        (1491.0 * scale) as usize,
                        (1422.0 * scale) as usize,
                    ];
                    let ap_lens = [(225.0 * scale) as usize, (556.0 * scale) as usize];
                    for c in 0..4 {
                        if st.rev_combs[c].len() != comb_lens[c].max(16) {
                            st.rev_combs[c] = vec![0.0; comb_lens[c].max(16)];
                            st.rev_comb_pos[c] = 0;
                        }
                    }
                    for a in 0..2 {
                        if st.rev_aps[a].len() != ap_lens[a].max(16) {
                            st.rev_aps[a] = vec![0.0; ap_lens[a].max(16)];
                            st.rev_ap_pos[a] = 0;
                        }
                    }
                    let fb = (0.45 + room_size.clamp(0.1, 0.96) * 0.48).min(0.95);
                    let damp1 = damping.clamp(0.0, 0.95);
                    let damp2 = 1.0 - damp1;
                    let wet = self.rt_cc_reverb.unwrap_or(*mix).clamp(0.0, 1.0);
                    let dry = 1.0 - wet * 0.45;

                    for i in 0..frames {
                        let x = in_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                        let mut sum = 0.0f32;
                        for c in 0..4 {
                            let buf = &mut st.rev_combs[c];
                            let p = st.rev_comb_pos[c];
                            let y = buf[p];
                            st.rev_comb_lp[c] = y * damp2 + st.rev_comb_lp[c] * damp1;
                            buf[p] = (x * 0.25 + st.rev_comb_lp[c] * fb).clamp(-2.0, 2.0);
                            st.rev_comb_pos[c] = (p + 1) % buf.len();
                            sum += y;
                        }
                        let mut ap_sig = sum;
                        for a in 0..2 {
                            let buf = &mut st.rev_aps[a];
                            let p = st.rev_ap_pos[a];
                            let delayed = buf[p];
                            let out_ap = -ap_sig + delayed;
                            buf[p] = (ap_sig + delayed * 0.5).clamp(-2.0, 2.0);
                            st.rev_ap_pos[a] = (p + 1) % buf.len();
                            ap_sig = out_ap;
                        }
                        self.mono_bufs[out_idx][i] = x * dry + ap_sig * wet;
                    }
                }

                DspOp::DspCode {
                    program,
                    p1,
                    p2,
                    enabled,
                } => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let in1_idx = node.in_mono[0];
                    let in2_idx = node.in_mono[1];
                    if !*enabled || program.code.is_empty() {
                        for i in 0..frames {
                            self.mono_bufs[out_idx][i] =
                                in1_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                        }
                    } else {
                        for i in 0..frames {
                            let a = in1_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                            let b = in2_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                            st.dsp_time += inv_sr;
                            self.mono_bufs[out_idx][i] = program.run_sample(
                                a,
                                b,
                                *p1,
                                *p2,
                                sr,
                                st.dsp_time,
                                &mut st.dsp_regs,
                            );
                        }
                    }
                }

                DspOp::Osc { wave, freq, gain } => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let fm_idx = node.in_mono[0];
                    if !st.smooth_init {
                        st.smooth_a = *freq;
                        st.smooth_b = *gain;
                        st.smooth_init = true;
                    }
                    for i in 0..frames {
                        st.smooth_a += (*freq - st.smooth_a) * 0.004;
                        st.smooth_b += (*gain - st.smooth_b) * 0.004;
                        let fm = fm_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                        let f = (st.smooth_a + fm * st.smooth_a * 0.5).clamp(1.0, sr * 0.45);
                        st.phase = (st.phase + f * inv_sr).fract();
                        self.mono_bufs[out_idx][i] = eval_wave(*wave, st.phase) * st.smooth_b;
                    }
                }

                DspOp::Lfo {
                    wave,
                    rate_hz,
                    depth,
                    offset,
                } => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let rate = rate_hz.clamp(0.01, 60.0);
                    for i in 0..frames {
                        st.phase = (st.phase + rate * inv_sr).fract();
                        self.mono_bufs[out_idx][i] = *offset + eval_wave(*wave, st.phase) * *depth;
                    }
                }

                DspOp::Filter {
                    mode,
                    cutoff_hz,
                    resonance,
                } => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let in_idx = node.in_mono[0];
                    if !st.smooth_init {
                        st.smooth_a = *cutoff_hz;
                        st.smooth_b = *resonance;
                        st.smooth_init = true;
                    }
                    for i in 0..frames {
                        st.smooth_a += (*cutoff_hz - st.smooth_a) * 0.004;
                        st.smooth_b += (*resonance - st.smooth_b) * 0.004;
                        let x = in_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                        let fc = st.smooth_a.clamp(25.0, sr * 0.42);
                        let g = (PI * fc * inv_sr).tan();
                        let q = (0.5 + st.smooth_b.clamp(0.0, 0.96) * 14.0).max(0.5);
                        let k = 1.0 / q;
                        let a1 = 1.0 / (1.0 + g * (g + k));
                        let a2 = g * a1;
                        let a3 = g * a2;
                        let v3 = x - st.ic2eq;
                        let v1 = a1 * st.ic1eq + a2 * v3;
                        let v2 = st.ic2eq + a2 * st.ic1eq + a3 * v3;
                        st.ic1eq = 2.0 * v1 - st.ic1eq;
                        st.ic2eq = 2.0 * v2 - st.ic2eq;
                        let y = match mode {
                            FilterMode::LowPass => v2,
                            FilterMode::BandPass => v1,
                            FilterMode::HighPass => x - k * v1 - v2,
                        };
                        self.mono_bufs[out_idx][i] = y.clamp(-4.0, 4.0);
                    }
                }

                DspOp::Gain { gain } => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let in_idx = node.in_mono[0];
                    if !st.smooth_init {
                        st.smooth_a = *gain;
                        st.smooth_init = true;
                    }
                    for i in 0..frames {
                        st.smooth_a += (*gain - st.smooth_a) * 0.005;
                        let x = in_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                        self.mono_bufs[out_idx][i] = x * st.smooth_a;
                    }
                }

                DspOp::Mixer => {
                    let Some(out_idx) = node.out_mono else { continue };
                    for i in 0..frames {
                        let mut sum = 0.0f32;
                        for b in node.in_mono.iter().flatten() {
                            sum += self.mono_bufs[*b][i];
                        }
                        self.mono_bufs[out_idx][i] = sum;
                    }
                }

                DspOp::Delay {
                    delay_ms,
                    feedback,
                    mix,
                } => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let in_idx = node.in_mono[0];
                    if st.delay_buf.len() != MAX_DELAY_SAMPLES {
                        st.delay_buf.resize(MAX_DELAY_SAMPLES, 0.0);
                        st.delay_pos = 0;
                    }
                    let d_samples = ((*delay_ms * 0.001 * sr) as usize).clamp(1, MAX_DELAY_SAMPLES - 2);
                    let fb = feedback.clamp(0.0, 0.94);
                    let wet = mix.clamp(0.0, 1.0);
                    let dry = 1.0 - wet;
                    for i in 0..frames {
                        let x = in_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                        let read_pos = (st.delay_pos + MAX_DELAY_SAMPLES - d_samples) % MAX_DELAY_SAMPLES;
                        let delayed = st.delay_buf[read_pos];
                        st.delay_buf[st.delay_pos] = (x + delayed * fb).clamp(-2.0, 2.0);
                        st.delay_pos = (st.delay_pos + 1) % MAX_DELAY_SAMPLES;
                        self.mono_bufs[out_idx][i] = x * dry + delayed * wet;
                    }
                }

                DspOp::AudioIn { gain, enabled } => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let mut pk = 0.0f32;
                    if *enabled {
                        if self.mic_scratch.len() < frames {
                            self.mic_scratch.resize(frames, 0.0);
                        }
                        self.mic_scratch[..frames].fill(0.0);
                        if let Some(ring_mx) = mic_ring {
                            if let Ok(mut ring) = ring_mx.try_lock() {
                                ring.pop_into(&mut self.mic_scratch[..frames]);
                            }
                        }
                        let g = gain.clamp(0.0, 4.0);
                        for i in 0..frames {
                            let s = (self.mic_scratch[i] * g).clamp(-1.5, 1.5);
                            self.mono_bufs[out_idx][i] = s;
                            pk = pk.max(s.abs());
                        }
                    }
                    if emit_telemetry {
                        in_peaks_out.insert(node.id, pk);
                    }
                }

                DspOp::Scope => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let in_idx = node.in_mono[0];
                    let cap = SCOPE_LEN * 2;
                    if st.scope_ring.len() != cap {
                        st.scope_ring.resize(cap, 0.0);
                        st.scope_pos = 0;
                    }
                    for i in 0..frames {
                        let x = in_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                        self.mono_bufs[out_idx][i] = x;
                        st.scope_ring[st.scope_pos] = x;
                        st.scope_pos = (st.scope_pos + 1) % cap;
                    }
                    if emit_telemetry {
                        let mut linear = Vec::with_capacity(cap);
                        linear.extend_from_slice(&st.scope_ring[st.scope_pos..]);
                        linear.extend_from_slice(&st.scope_ring[..st.scope_pos]);
                        let mut start = 0usize;
                        for k in 1..SCOPE_LEN {
                            if linear[k - 1] <= 0.0 && linear[k] > 0.0 {
                                start = k;
                                break;
                            }
                        }
                        scopes_out.insert(node.id, linear[start..start + SCOPE_LEN].to_vec());
                    }
                }

                DspOp::Spectrum => {
                    let Some(out_idx) = node.out_mono else { continue };
                    let in_idx = node.in_mono[0];
                    if st.fft_ring.len() != FFT_SIZE {
                        st.fft_ring.resize(FFT_SIZE, 0.0);
                        st.fft_pos = 0;
                    }
                    for i in 0..frames {
                        let x = in_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0);
                        self.mono_bufs[out_idx][i] = x;
                        st.fft_ring[st.fft_pos] = x;
                        st.fft_pos = (st.fft_pos + 1) % FFT_SIZE;
                    }
                    if emit_telemetry {
                        let bars = compute_spectrum_bars(&st.fft_ring, st.fft_pos, sr);
                        for (dst, src) in st.spectrum_smooth.iter_mut().zip(bars.iter()) {
                            if *src > *dst {
                                *dst = *src;
                            } else {
                                *dst = (*dst * 0.84).max(*src);
                            }
                        }
                        spectra_out.insert(node.id, st.spectrum_smooth.clone());
                    }
                }

                DspOp::Out { gain, muted } => {
                    let l_idx = node.in_mono[0];
                    let r_idx = node.in_mono[1].or(l_idx);
                    let g = if *muted { 0.0 } else { gain.clamp(0.0, 1.5) };
                    let mut pk_l = 0.0f32;
                    let mut pk_r = 0.0f32;
                    for i in 0..frames {
                        let sl = l_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0) * g;
                        let sr_s = r_idx.map(|idx| self.mono_bufs[idx][i]).unwrap_or(0.0) * g;
                        let cl = sl.tanh();
                        let cr = sr_s.tanh();
                        out_l[i] += cl;
                        out_r[i] += cr;
                        pk_l = pk_l.max(cl.abs());
                        pk_r = pk_r.max(cr.abs());
                    }
                    if emit_telemetry {
                        peaks_out.insert(node.id, (pk_l, pk_r));
                    }
                }
            }
        }

        for i in 0..frames {
            out_l[i] = out_l[i].clamp(-0.98, 0.98);
            out_r[i] = out_r[i].clamp(-0.98, 0.98);
        }
    }
}

#[inline]
pub fn midi_to_hz(note: f32) -> f32 {
    440.0 * 2.0_f32.powf((note - 69.0) / 12.0)
}

#[inline]
fn eval_wave(wave: OscWave, phase: f32) -> f32 {
    match wave {
        OscWave::Sine => (phase * TAU).sin(),
        OscWave::Saw => 2.0 * phase - 1.0,
        OscWave::Square => {
            if phase < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
        OscWave::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
    }
}

/// Pure-Rust 512-point Hann-windowed Radix-2 Cooley-Tukey FFT -> 48 log-spaced bars (0..1).
fn compute_spectrum_bars(ring: &[f32], pos: usize, sr: f32) -> Vec<f32> {
    let n = FFT_SIZE;
    let mut re = [0.0f32; FFT_SIZE];
    let mut im = [0.0f32; FFT_SIZE];
    for i in 0..n {
        let s = ring[(pos + i) % n];
        let win = 0.5 * (1.0 - (TAU * i as f32 / (n - 1) as f32).cos());
        re[i] = s * win;
    }

    // Bit-reversal permutation
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    // Butterfly stages
    let mut len = 2usize;
    while len <= n {
        let ang = -TAU / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let half = len / 2;
        let mut i = 0;
        while i < n {
            let (mut w_re, mut w_im) = (1.0f32, 0.0f32);
            for k in 0..half {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + half] * w_re - im[i + k + half] * w_im;
                let v_im = re[i + k + half] * w_im + im[i + k + half] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + half] = u_re - v_re;
                im[i + k + half] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
            i += len;
        }
        len <<= 1;
    }

    // Map FFT bins logarithmically from 45 Hz to 14 kHz into SPECTRUM_BINS normalized dB bars.
    let f_min = 45.0_f32;
    let f_max = (sr * 0.42).min(14_000.0);
    let ratio = f_max / f_min;
    let bin_hz = sr / n as f32;
    let mut bars = vec![0.0f32; SPECTRUM_BINS];

    for b in 0..SPECTRUM_BINS {
        let f0 = f_min * ratio.powf(b as f32 / SPECTRUM_BINS as f32);
        let f1 = f_min * ratio.powf((b + 1) as f32 / SPECTRUM_BINS as f32);
        let k0 = ((f0 / bin_hz).floor() as usize).clamp(1, n / 2 - 1);
        let k1 = ((f1 / bin_hz).ceil() as usize).clamp(k0, n / 2 - 1);
        let mut mag = 0.0f32;
        for k in k0..=k1 {
            let m = (re[k] * re[k] + im[k] * im[k]).sqrt() * (2.0 / n as f32);
            mag = mag.max(m);
        }
        let db = 20.0 * (mag.max(1e-5)).log10(); // -100 .. 0 dB
        bars[b] = ((db + 64.0) / 60.0).clamp(0.0, 1.0);
    }
    bars
}

fn compile_audio_snapshot(schematic: &Schematic) -> AudioGraphSnapshot {
    compile_module_audio(&schematic.root)
}

fn compile_module_audio(module: &Module) -> AudioGraphSnapshot {
    let mut dsp_ids: Vec<NodeId> = module
        .nodes
        .iter()
        .filter(|n| is_dsp_node(&n.kind))
        .map(|n| n.id)
        .collect();
    dsp_ids.sort_unstable();

    if dsp_ids.is_empty() {
        return AudioGraphSnapshot::default();
    }

    let id_set: std::collections::HashSet<NodeId> = dsp_ids.iter().copied().collect();
    let mut indeg: HashMap<NodeId, usize> = dsp_ids.iter().map(|&id| (id, 0)).collect();
    let mut adj: HashMap<NodeId, Vec<NodeId>> = dsp_ids.iter().map(|&id| (id, Vec::new())).collect();
    let mut incoming_mono: HashMap<(NodeId, usize), NodeId> = HashMap::new();
    let mut incoming_poly: HashMap<(NodeId, usize), NodeId> = HashMap::new();
    let mut incoming_midi: HashMap<(NodeId, usize), NodeId> = HashMap::new();

    for w in &module.wires {
        if id_set.contains(&w.from_node) && id_set.contains(&w.to_node) {
            let from_ty = module
                .node(w.from_node)
                .and_then(|n| n.output_pins().get(w.from_pin).map(|p| p.ty));
            let to_ty = module
                .node(w.to_node)
                .and_then(|n| n.input_pins().get(w.to_pin).map(|p| p.ty));

            let matched = match (from_ty, to_ty) {
                (Some(PinType::Audio), Some(PinType::Audio)) => {
                    incoming_mono.insert((w.to_node, w.to_pin), w.from_node);
                    true
                }
                (Some(PinType::Poly), Some(PinType::Poly)) => {
                    incoming_poly.insert((w.to_node, w.to_pin), w.from_node);
                    true
                }
                (Some(PinType::Midi), Some(PinType::Midi)) => {
                    incoming_midi.insert((w.to_node, w.to_pin), w.from_node);
                    true
                }
                _ => false,
            };
            if matched {
                adj.get_mut(&w.from_node).unwrap().push(w.to_node);
                *indeg.get_mut(&w.to_node).unwrap() += 1;
            }
        }
    }

    let mut q: VecDeque<NodeId> = dsp_ids
        .iter()
        .copied()
        .filter(|id| indeg[id] == 0)
        .collect();
    let mut order = Vec::with_capacity(dsp_ids.len());
    while let Some(u) = q.pop_front() {
        order.push(u);
        for &v in &adj[&u] {
            let d = indeg.get_mut(&v).unwrap();
            *d = d.saturating_sub(1);
            if *d == 0 {
                q.push_back(v);
            }
        }
    }
    for id in dsp_ids {
        if !order.contains(&id) {
            order.push(id);
        }
    }

    let mut mono_buf_of: HashMap<NodeId, usize> = HashMap::new();
    let mut poly_buf_of: HashMap<NodeId, usize> = HashMap::new();
    let mut mono_count = 0usize;
    let mut poly_count = 0usize;

    for &id in &order {
        if let Some(n) = module.node(id) {
            match n.kind {
                NodeKind::PolyOsc { .. }
                | NodeKind::PolyFilter { .. }
                | NodeKind::PolyAdsr { .. } => {
                    poly_buf_of.insert(id, poly_count);
                    poly_count += 1;
                }
                NodeKind::MidiKeyboard { .. }
                | NodeKind::StepSequencer { .. }
                | NodeKind::MidiArp { .. }
                | NodeKind::AudioOut { .. } => {}
                _ => {
                    mono_buf_of.insert(id, mono_count);
                    mono_count += 1;
                }
            }
        }
    }

    let mut compiled = Vec::with_capacity(order.len());
    for id in order {
        let Some(node) = module.node(id) else { continue };
        let mut in_mono = [None; 4];
        let mut in_poly = [None; 2];
        let mut midi_src = None;
        let out_mono = mono_buf_of.get(&id).copied();
        let out_poly = poly_buf_of.get(&id).copied();

        let op = match &node.kind {
            NodeKind::MidiKeyboard { held_notes, .. }
            | NodeKind::StepSequencer { held_notes, .. }
            | NodeKind::MidiArp { held_notes, .. } => DspOp::MidiKeyboard {
                held_notes: held_notes.clone(),
            },
            NodeKind::PolyOsc {
                waveform,
                semitones,
                detune_cents,
                gain,
            } => {
                midi_src = incoming_midi.get(&(id, 0)).copied();
                DspOp::PolyOsc {
                    wave: *waveform,
                    semitones: *semitones as f32,
                    detune_cents: *detune_cents as f32,
                    gain: *gain as f32,
                }
            }
            NodeKind::PolyFilter {
                mode,
                cutoff_hz,
                resonance,
                env_amt_hz,
            } => {
                if let Some(&src) = incoming_poly.get(&(id, 0)) {
                    in_poly[0] = poly_buf_of.get(&src).copied();
                }
                midi_src = incoming_midi.get(&(id, 3)).copied();
                DspOp::PolyFilter {
                    mode: *mode,
                    cutoff_hz: *cutoff_hz as f32,
                    resonance: *resonance as f32,
                    env_amt_hz: *env_amt_hz as f32,
                }
            }
            NodeKind::PolyAdsr {
                attack_ms,
                decay_ms,
                sustain,
                release_ms,
            } => {
                if let Some(&src) = incoming_poly.get(&(id, 0)) {
                    in_poly[0] = poly_buf_of.get(&src).copied();
                }
                midi_src = incoming_midi.get(&(id, 1)).copied();
                DspOp::PolyAdsr {
                    attack_ms: *attack_ms as f32,
                    decay_ms: *decay_ms as f32,
                    sustain: *sustain as f32,
                    release_ms: *release_ms as f32,
                }
            }
            NodeKind::PolyCombiner { gain } => {
                for pin in 0..2 {
                    if let Some(&src) = incoming_poly.get(&(id, pin)) {
                        in_poly[pin] = poly_buf_of.get(&src).copied();
                    }
                }
                DspOp::PolyCombiner {
                    gain: *gain as f32,
                }
            }
            NodeKind::AudioDrive { mode, drive, mix } => {
                if let Some(&src) = incoming_mono.get(&(id, 0)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                DspOp::Drive {
                    mode: *mode,
                    drive: *drive as f32,
                    mix: *mix as f32,
                }
            }
            NodeKind::AudioChorus {
                rate_hz,
                depth_ms,
                mix,
            } => {
                if let Some(&src) = incoming_mono.get(&(id, 0)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                DspOp::Chorus {
                    rate_hz: *rate_hz as f32,
                    depth_ms: *depth_ms as f32,
                    mix: *mix as f32,
                }
            }
            NodeKind::AudioReverb {
                room_size,
                damping,
                mix,
            } => {
                if let Some(&src) = incoming_mono.get(&(id, 0)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                DspOp::Reverb {
                    room_size: *room_size as f32,
                    damping: *damping as f32,
                    mix: *mix as f32,
                }
            }
            NodeKind::DspCodeCard { code, enabled, .. } => {
                if let Some(&src) = incoming_mono.get(&(id, 0)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                if let Some(&src) = incoming_mono.get(&(id, 1)) {
                    in_mono[1] = mono_buf_of.get(&src).copied();
                }
                let p1 = node.input_values.get(2).map(|v| v.as_f64() as f32).unwrap_or(0.0);
                let p2 = node.input_values.get(3).map(|v| v.as_f64() as f32).unwrap_or(0.0);
                let program = if *enabled {
                    compile_dsp_code(code).unwrap_or_default()
                } else {
                    CompiledDspProgram::default()
                };
                DspOp::DspCode {
                    program,
                    p1,
                    p2,
                    enabled: *enabled,
                }
            }
            NodeKind::AudioOsc {
                waveform,
                freq,
                gain,
            } => {
                if let Some(&src) = incoming_mono.get(&(id, 2)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                DspOp::Osc {
                    wave: *waveform,
                    freq: *freq as f32,
                    gain: *gain as f32,
                }
            }
            NodeKind::AudioLfo {
                waveform,
                rate_hz,
                depth,
                offset,
                ..
            } => DspOp::Lfo {
                wave: *waveform,
                rate_hz: *rate_hz as f32,
                depth: *depth as f32,
                offset: *offset as f32,
            },
            NodeKind::AudioFilter {
                mode,
                cutoff_hz,
                resonance,
            } => {
                if let Some(&src) = incoming_mono.get(&(id, 0)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                DspOp::Filter {
                    mode: *mode,
                    cutoff_hz: *cutoff_hz as f32,
                    resonance: *resonance as f32,
                }
            }
            NodeKind::AudioGain { gain } => {
                if let Some(&src) = incoming_mono.get(&(id, 0)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                DspOp::Gain {
                    gain: *gain as f32,
                }
            }
            NodeKind::AudioMixer => {
                for pin in 0..4 {
                    if let Some(&src) = incoming_mono.get(&(id, pin)) {
                        in_mono[pin] = mono_buf_of.get(&src).copied();
                    }
                }
                DspOp::Mixer
            }
            NodeKind::AudioDelay {
                delay_ms,
                feedback,
                mix,
            } => {
                if let Some(&src) = incoming_mono.get(&(id, 0)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                DspOp::Delay {
                    delay_ms: *delay_ms as f32,
                    feedback: *feedback as f32,
                    mix: *mix as f32,
                }
            }
            NodeKind::AudioIn { gain, enabled } => DspOp::AudioIn {
                gain: *gain as f32,
                enabled: *enabled,
            },
            NodeKind::AudioScope => {
                if let Some(&src) = incoming_mono.get(&(id, 0)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                DspOp::Scope
            }
            NodeKind::AudioSpectrum => {
                if let Some(&src) = incoming_mono.get(&(id, 0)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                DspOp::Spectrum
            }
            NodeKind::AudioOut { gain, muted } => {
                if let Some(&src) = incoming_mono.get(&(id, 0)) {
                    in_mono[0] = mono_buf_of.get(&src).copied();
                }
                if let Some(&src) = incoming_mono.get(&(id, 1)) {
                    in_mono[1] = mono_buf_of.get(&src).copied();
                }
                DspOp::Out {
                    gain: *gain as f32,
                    muted: *muted,
                }
            }
            _ => continue,
        };

        compiled.push(CompiledDspNode {
            id,
            op,
            in_mono,
            in_poly,
            midi_src,
            out_mono,
            out_poly,
        });
    }

    AudioGraphSnapshot {
        nodes: compiled,
        mono_buf_count: mono_count,
        poly_buf_count: poly_count,
    }
}

fn is_dsp_node(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::AudioOsc { .. }
            | NodeKind::AudioLfo { .. }
            | NodeKind::AudioFilter { .. }
            | NodeKind::AudioGain { .. }
            | NodeKind::AudioMixer
            | NodeKind::AudioDelay { .. }
            | NodeKind::AudioScope
            | NodeKind::AudioSpectrum
            | NodeKind::AudioIn { .. }
            | NodeKind::AudioOut { .. }
            | NodeKind::MidiKeyboard { .. }
            | NodeKind::PolyOsc { .. }
            | NodeKind::PolyFilter { .. }
            | NodeKind::PolyAdsr { .. }
            | NodeKind::PolyCombiner { .. }
            | NodeKind::StepSequencer { .. }
            | NodeKind::MidiArp { .. }
            | NodeKind::AudioDrive { .. }
            | NodeKind::AudioChorus { .. }
            | NodeKind::AudioReverb { .. }
            | NodeKind::DspCodeCard { .. }
    )
}

struct RecorderState {
    recording: bool,
    playing_back: bool,
    sample_rate: u32,
    rec_l: Vec<f32>,
    rec_r: Vec<f32>,
    play_pos: usize,
}

impl Default for RecorderState {
    fn default() -> Self {
        Self {
            recording: false,
            playing_back: false,
            sample_rate: 48_000,
            rec_l: Vec::new(),
            rec_r: Vec::new(),
            play_pos: 0,
        }
    }
}

impl RecorderState {
    fn recorded_secs(&self) -> f32 {
        let sr = self.sample_rate.max(8000) as f32;
        self.rec_l.len() as f32 / sr
    }

    fn playback_secs(&self) -> f32 {
        let sr = self.sample_rate.max(8000) as f32;
        self.play_pos as f32 / sr
    }

    fn process_io(&mut self, buf_l: &mut [f32], buf_r: &mut [f32]) {
        let frames = buf_l.len().min(buf_r.len());
        if self.recording {
            let remain = MAX_RECORD_SAMPLES.saturating_sub(self.rec_l.len());
            let take = frames.min(remain);
            if take > 0 {
                self.rec_l.extend_from_slice(&buf_l[..take]);
                self.rec_r.extend_from_slice(&buf_r[..take]);
            }
            if self.rec_l.len() >= MAX_RECORD_SAMPLES {
                self.recording = false;
            }
        }
        if self.playing_back {
            let total = self.rec_l.len().min(self.rec_r.len());
            for i in 0..frames {
                if self.play_pos < total {
                    buf_l[i] = (buf_l[i] + self.rec_l[self.play_pos]).clamp(-1.0, 1.0);
                    buf_r[i] = (buf_r[i] + self.rec_r[self.play_pos]).clamp(-1.0, 1.0);
                    self.play_pos += 1;
                } else {
                    self.playing_back = false;
                    self.play_pos = 0;
                    break;
                }
            }
        }
    }
}

struct SharedBridge {
    pending_snapshot: Mutex<Option<AudioGraphSnapshot>>,
    telemetry: Mutex<AudioTelemetry>,
    mic_ring: Mutex<MicRing>,
    recorder: Mutex<RecorderState>,
    rt_sync: RtSyncBus,
    rt_ui_mirror: Mutex<Vec<RtMidiEvent>>,
    seq_step_atomic: AtomicU32,
}

/// Real-time cross-platform audio engine (`cpal` output + optional mic/line input)
/// with graceful software fallback if no audio hardware is attached.
pub struct AudioEngine {
    shared: Arc<SharedBridge>,
    _out_stream: Option<cpal::Stream>,
    _in_stream: Option<cpal::Stream>,
    offline_proc: Option<AudioProcessor>,
    offline_buf_l: Vec<f32>,
    offline_buf_r: Vec<f32>,
}

impl AudioEngine {
    pub fn start() -> Self {
        let rt_udp_port = std::env::var("FF_RT_UDP_PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(7426);
        let shared = Arc::new(SharedBridge {
            pending_snapshot: Mutex::new(None),
            telemetry: Mutex::new(AudioTelemetry::default()),
            mic_ring: Mutex::new(MicRing::new(MIC_RING_CAP)),
            recorder: Mutex::new(RecorderState::default()),
            rt_sync: RtSyncBus::start(rt_udp_port, None),
            rt_ui_mirror: Mutex::new(Vec::with_capacity(64)),
            seq_step_atomic: AtomicU32::new(0),
        });

        let in_stream = match try_start_cpal_input(shared.clone()) {
            Ok((stream, in_name)) => {
                if let Ok(mut t) = shared.telemetry.lock() {
                    t.input_device_name = in_name;
                    t.input_active = true;
                }
                Some(stream)
            }
            Err(_) => None,
        };

        match try_start_cpal_output(shared.clone()) {
            Ok((stream, device_name, sample_rate)) => {
                if let Ok(mut r) = shared.recorder.lock() {
                    r.sample_rate = sample_rate;
                }
                if let Ok(mut t) = shared.telemetry.lock() {
                    t.device_name = device_name;
                    t.sample_rate = sample_rate;
                    t.active = true;
                }
                Self {
                    shared,
                    _out_stream: Some(stream),
                    _in_stream: in_stream,
                    offline_proc: None,
                    offline_buf_l: Vec::new(),
                    offline_buf_r: Vec::new(),
                }
            }
            Err(reason) => {
                if let Ok(mut r) = shared.recorder.lock() {
                    r.sample_rate = 48_000;
                }
                if let Ok(mut t) = shared.telemetry.lock() {
                    t.device_name = format!("Offline ({})", reason);
                    t.sample_rate = 48_000;
                    t.active = false;
                }
                Self {
                    shared,
                    _out_stream: None,
                    _in_stream: in_stream,
                    offline_proc: Some(AudioProcessor::new(48_000.0)),
                    offline_buf_l: vec![0.0; 768],
                    offline_buf_r: vec![0.0; 768],
                }
            }
        }
    }

    pub fn start_recording(&mut self) {
        if let Ok(mut rec) = self.shared.recorder.lock() {
            rec.playing_back = false;
            rec.play_pos = 0;
            rec.rec_l.clear();
            rec.rec_r.clear();
            rec.recording = true;
        }
    }

    pub fn stop_recording(&mut self) -> f32 {
        if let Ok(mut rec) = self.shared.recorder.lock() {
            rec.recording = false;
            return rec.recorded_secs();
        }
        0.0
    }

    pub fn start_playback(&mut self) -> Result<f32, String> {
        let mut rec = self
            .shared
            .recorder
            .lock()
            .map_err(|_| "Recorder lock poisoned".to_string())?;
        rec.recording = false;
        if rec.rec_l.is_empty() {
            return Err("No recorded or loaded audio to play back".into());
        }
        rec.play_pos = 0;
        rec.playing_back = true;
        Ok(rec.recorded_secs())
    }

    pub fn stop_playback(&mut self) {
        if let Ok(mut rec) = self.shared.recorder.lock() {
            rec.playing_back = false;
            rec.play_pos = 0;
        }
    }

    pub fn clear_recording(&mut self) {
        if let Ok(mut rec) = self.shared.recorder.lock() {
            rec.recording = false;
            rec.playing_back = false;
            rec.play_pos = 0;
            rec.rec_l.clear();
            rec.rec_r.clear();
        }
    }

    pub fn save_wav(&self, path: &std::path::Path) -> Result<(usize, u32, f32), String> {
        let (sr, left, right) = {
            let rec = self
                .shared
                .recorder
                .lock()
                .map_err(|_| "Recorder lock poisoned".to_string())?;
            if rec.rec_l.is_empty() {
                return Err("Nothing recorded yet — hit Rec first or use bounce/render".into());
            }
            (rec.sample_rate.max(8000), rec.rec_l.clone(), rec.rec_r.clone())
        };
        crate::wav::write_wav_stereo(path, sr, &left, &right)?;
        let frames = left.len().min(right.len());
        Ok((frames, sr, frames as f32 / sr as f32))
    }

    pub fn load_wav(&mut self, path: &std::path::Path) -> Result<(usize, u32, f32), String> {
        let (src_sr, src_l, src_r) = crate::wav::read_wav_stereo(path)?;
        let mut rec = self
            .shared
            .recorder
            .lock()
            .map_err(|_| "Recorder lock poisoned".to_string())?;
        rec.recording = false;
        rec.playing_back = false;
        rec.play_pos = 0;
        let dst_sr = rec.sample_rate.max(8000);
        if src_sr == dst_sr || src_l.is_empty() {
            rec.rec_l = src_l;
            rec.rec_r = src_r;
        } else {
            let ratio = src_sr as f64 / dst_sr as f64;
            let dst_len = ((src_l.len() as f64 / ratio).round() as usize).min(MAX_RECORD_SAMPLES);
            let mut out_l = Vec::with_capacity(dst_len);
            let mut out_r = Vec::with_capacity(dst_len);
            for i in 0..dst_len {
                let pos = i as f64 * ratio;
                let idx = (pos.floor() as usize).min(src_l.len() - 1);
                let next = (idx + 1).min(src_l.len() - 1);
                let frac = (pos - idx as f64) as f32;
                out_l.push(src_l[idx] * (1.0 - frac) + src_l[next] * frac);
                out_r.push(src_r[idx] * (1.0 - frac) + src_r[next] * frac);
            }
            rec.rec_l = out_l;
            rec.rec_r = out_r;
        }
        let frames = rec.rec_l.len();
        Ok((frames, dst_sr, frames as f32 / dst_sr as f32))
    }

    /// Offline high-speed stereo bounce of the current schematic (including sequencer motion) to `.wav`.
    pub fn render_to_wav(
        &mut self,
        schematic: &Schematic,
        duration_secs: f32,
        path: &std::path::Path,
    ) -> Result<(usize, u32, f32), String> {
        let secs = duration_secs.clamp(0.25, 120.0);
        let sr = self
            .shared
            .recorder
            .lock()
            .map(|r| r.sample_rate.max(8000))
            .unwrap_or(48_000);
        let total_frames = (secs * sr as f32) as usize;
        let block = 512usize;
        let mut sc_clone = schematic.clone();
        let mut proc = AudioProcessor::new(sr as f32);
        let mut all_l = Vec::with_capacity(total_frames);
        let mut all_r = Vec::with_capacity(total_frames);
        let mut bl = vec![0.0f32; block];
        let mut br = vec![0.0f32; block];
        let mut scopes = HashMap::new();
        let mut spectra = HashMap::new();
        let mut peaks = HashMap::new();
        let mut in_peaks = HashMap::new();
        let mut voices = HashMap::new();
        let block_dt = block as f64 / sr as f64;

        let mut rendered = 0usize;
        while rendered < total_frames {
            let n = block.min(total_frames - rendered);
            crate::eval::evaluate_schematic(&mut sc_clone, block_dt);
            proc.snapshot = compile_audio_snapshot(&sc_clone);
            proc.process_block(
                &mut bl[..n],
                &mut br[..n],
                None,
                &mut scopes,
                &mut spectra,
                &mut peaks,
                &mut in_peaks,
                &mut voices,
                false,
            );
            all_l.extend_from_slice(&bl[..n]);
            all_r.extend_from_slice(&br[..n]);
            rendered += n;
        }
        crate::wav::write_wav_stereo(path, sr, &all_l, &all_r)?;
        // Also load into playback buffer so the user can immediately hit Play!
        if let Ok(mut rec) = self.shared.recorder.lock() {
            rec.recording = false;
            rec.playing_back = false;
            rec.play_pos = 0;
            rec.rec_l = all_l;
            rec.rec_r = all_r;
        }
        Ok((total_frames, sr, secs))
    }

    pub fn rt_sync_status(&self) -> RtSyncStatus {
        self.shared.rt_sync.status()
    }

    pub fn set_rt_telemetry_target(&self, target: Option<SocketAddr>) {
        self.shared.rt_sync.set_telemetry_target(target);
    }

    /// Mirror any sub-millisecond UDP/SHM MIDI & CC events into the schematic UI nodes
    /// (so on-screen piano keys, knobs, and sequencer stay visually in sync).
    pub fn mirror_rt_events_to_schematic(&self, schematic: &mut Schematic) {
        let events: Vec<RtMidiEvent> = {
            let Ok(mut g) = self.shared.rt_ui_mirror.try_lock() else {
                return;
            };
            if g.is_empty() {
                return;
            }
            std::mem::take(&mut *g)
        };
        for ev in events {
            match ev {
                RtMidiEvent::NoteOn { note, .. } => {
                    for n in &mut schematic.root.nodes {
                        if let NodeKind::MidiKeyboard {
                            held_notes,
                            last_note,
                            ..
                        } = &mut n.kind
                        {
                            if !held_notes.contains(&note) {
                                held_notes.push(note);
                            }
                            *last_note = Some(note);
                            break;
                        }
                    }
                }
                RtMidiEvent::NoteOff { note, .. } => {
                    for n in &mut schematic.root.nodes {
                        if let NodeKind::MidiKeyboard { held_notes, .. } = &mut n.kind {
                            held_notes.retain(|&k| k != note);
                            break;
                        }
                    }
                }
                RtMidiEvent::AllNotesOff => {
                    for n in &mut schematic.root.nodes {
                        if let NodeKind::MidiKeyboard { held_notes, .. } = &mut n.kind {
                            held_notes.clear();
                        }
                    }
                }
                RtMidiEvent::ClockStart => {
                    for n in &mut schematic.root.nodes {
                        if let NodeKind::StepSequencer { playing, .. } = &mut n.kind {
                            *playing = true;
                        }
                    }
                }
                RtMidiEvent::ClockStop => {
                    for n in &mut schematic.root.nodes {
                        if let NodeKind::StepSequencer { playing, .. } = &mut n.kind {
                            *playing = false;
                        }
                    }
                }
                RtMidiEvent::ControlChange { cc, value, .. } => {
                    let norm = (value as f64 / 127.0).clamp(0.0, 1.0);
                    for n in &mut schematic.root.nodes {
                        let lbl = n.label.to_ascii_lowercase();
                        if let NodeKind::Knob { value: v, min, max, .. } = &mut n.kind {
                            if (cc == 74 && lbl.contains("cutoff"))
                                || (cc == 71 && lbl.contains("reso"))
                                || (cc == 94 && lbl.contains("drive"))
                                || (cc == 91 && lbl.contains("reverb"))
                            {
                                *v = *min + (*max - *min) * norm;
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn sync(&mut self, schematic: &Schematic) -> AudioTelemetry {
        for n in &schematic.root.nodes {
            if let NodeKind::StepSequencer { current_step, .. } = &n.kind {
                self.shared
                    .seq_step_atomic
                    .store(*current_step as u32, Ordering::Relaxed);
                break;
            }
        }
        let snap = compile_audio_snapshot(schematic);
        if let Some(proc) = &mut self.offline_proc {
            let mut rt_ev = Vec::new();
            self.shared.rt_sync.drain_into(&mut rt_ev);
            if !rt_ev.is_empty() {
                proc.apply_rt_midi_events(&rt_ev);
                if let Ok(mut m) = self.shared.rt_ui_mirror.try_lock() {
                    m.extend(rt_ev);
                }
            }
            proc.snapshot = snap;
            let mut scopes = HashMap::new();
            let mut spectra = HashMap::new();
            let mut peaks = HashMap::new();
            let mut in_peaks = HashMap::new();
            let mut voices = HashMap::new();
            proc.process_block(
                &mut self.offline_buf_l,
                &mut self.offline_buf_r,
                Some(&self.shared.mic_ring),
                &mut scopes,
                &mut spectra,
                &mut peaks,
                &mut in_peaks,
                &mut voices,
                true,
            );
            publish_rt_telemetry_block(&self.shared, 48_000, &peaks, &spectra, &voices);
            let (recording, playing_back, recorded_secs, playback_secs) =
                if let Ok(mut rec) = self.shared.recorder.lock() {
                    rec.process_io(&mut self.offline_buf_l, &mut self.offline_buf_r);
                    (
                        rec.recording,
                        rec.playing_back,
                        rec.recorded_secs(),
                        rec.playback_secs(),
                    )
                } else {
                    (false, false, 0.0, 0.0)
                };
            if let Ok(mut t) = self.shared.telemetry.lock() {
                t.scopes = scopes;
                t.spectra = spectra;
                t.peaks = peaks;
                t.input_peaks = in_peaks;
                t.active_voices = voices;
                t.recording = recording;
                t.playing_back = playing_back;
                t.recorded_secs = recorded_secs;
                t.playback_secs = playback_secs;
                return t.clone();
            }
        } else if let Ok(mut slot) = self.shared.pending_snapshot.try_lock() {
            *slot = Some(snap);
        }

        let mut out = self
            .shared
            .telemetry
            .try_lock()
            .map(|t| t.clone())
            .unwrap_or_default();
        if let Ok(rec) = self.shared.recorder.try_lock() {
            out.recording = rec.recording;
            out.playing_back = rec.playing_back;
            out.recorded_secs = rec.recorded_secs();
            out.playback_secs = rec.playback_secs();
        }
        out
    }
}

fn try_start_cpal_input(shared: Arc<SharedBridge>) -> Result<(cpal::Stream, String), String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "no input device".to_string())?;
    let name = device.name().unwrap_or_else(|_| "Default Mic".into());
    let supported = device.default_input_config().map_err(|e| e.to_string())?;
    let channels = supported.channels() as usize;
    let config: cpal::StreamConfig = supported.into();
    let mut mono_scratch = Vec::with_capacity(1024);

    let stream = device
        .build_input_stream(
            &config,
            move |data: &[f32], _| {
                mono_scratch.clear();
                let ch = channels.max(1);
                for frame in data.chunks(ch) {
                    mono_scratch.push(frame[0]);
                }
                if let Ok(mut ring) = shared.mic_ring.try_lock() {
                    ring.push_slice(&mono_scratch);
                }
            },
            |_| {},
            None,
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name))
}

fn try_start_cpal_output(shared: Arc<SharedBridge>) -> Result<(cpal::Stream, String, u32), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default output device".to_string())?;
    let name = device
        .name()
        .unwrap_or_else(|_| "Default Audio".to_string());
    let supported = device
        .default_output_config()
        .map_err(|e| e.to_string())?;
    let sample_format = supported.sample_format();
    let sample_rate = supported.sample_rate().0;
    let channels = supported.channels() as usize;
    #[allow(unused_mut)]
    let mut config: cpal::StreamConfig = supported.into();
    // On Linux ALSA, request a tight 256-frame (~5.3 ms) buffer for crisp hardware MIDI feel;
    // Windows WASAPI & macOS CoreAudio already use native low-latency defaults.
    #[cfg(target_os = "linux")]
    if sample_format == cpal::SampleFormat::F32 {
        let mut low_lat_cfg = config.clone();
        low_lat_cfg.buffer_size = cpal::BufferSize::Fixed(256);
        if device
            .build_output_stream(&low_lat_cfg, |_: &mut [f32], _| {}, |_| {}, None)
            .is_ok()
        {
            config = low_lat_cfg;
        }
    }

    let stream = match sample_format {
        cpal::SampleFormat::F32 => {
            build_typed_output_stream::<f32>(&device, &config, shared, sample_rate, channels)?
        }
        cpal::SampleFormat::I16 => {
            build_typed_output_stream::<i16>(&device, &config, shared, sample_rate, channels)?
        }
        cpal::SampleFormat::U16 => {
            build_typed_output_stream::<u16>(&device, &config, shared, sample_rate, channels)?
        }
        other => {
            return Err(format!("Unsupported output sample format: {:?}", other));
        }
    };

    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name, sample_rate))
}

fn build_typed_output_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    shared: Arc<SharedBridge>,
    sample_rate: u32,
    channels: usize,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let mut proc = AudioProcessor::new(sample_rate as f32);
    let mut tmp_l = vec![0.0f32; 1024];
    let mut tmp_r = vec![0.0f32; 1024];
    let mut scopes_scratch: HashMap<NodeId, Vec<f32>> = HashMap::new();
    let mut spectra_scratch: HashMap<NodeId, Vec<f32>> = HashMap::new();
    let mut peaks_scratch: HashMap<NodeId, (f32, f32)> = HashMap::new();
    let mut in_peaks_scratch: HashMap<NodeId, f32> = HashMap::new();
    let mut voices_scratch: HashMap<NodeId, usize> = HashMap::new();
    let mut rt_ev_scratch: Vec<RtMidiEvent> = Vec::with_capacity(64);
    let mut telem_div: u32 = 0;

    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                if let Ok(mut slot) = shared.pending_snapshot.try_lock() {
                    if let Some(new_snap) = slot.take() {
                        proc.snapshot = new_snap;
                    }
                }

                // Sub-millisecond UDP + POSIX SHM MIDI/CC fast path directly on the audio thread!
                shared.rt_sync.drain_into(&mut rt_ev_scratch);
                if !rt_ev_scratch.is_empty() {
                    proc.apply_rt_midi_events(&rt_ev_scratch);
                    if let Ok(mut m) = shared.rt_ui_mirror.try_lock() {
                        if m.len() < 256 {
                            m.extend_from_slice(&rt_ev_scratch);
                        }
                    }
                }

                let frames = data.len() / channels.max(1);
                if tmp_l.len() < frames {
                    tmp_l.resize(frames, 0.0);
                    tmp_r.resize(frames, 0.0);
                }

                telem_div = telem_div.wrapping_add(1);
                let emit = telem_div % 2 == 0;
                if emit {
                    scopes_scratch.clear();
                    spectra_scratch.clear();
                    peaks_scratch.clear();
                    in_peaks_scratch.clear();
                    voices_scratch.clear();
                }

                proc.process_block(
                    &mut tmp_l[..frames],
                    &mut tmp_r[..frames],
                    Some(&shared.mic_ring),
                    &mut scopes_scratch,
                    &mut spectra_scratch,
                    &mut peaks_scratch,
                    &mut in_peaks_scratch,
                    &mut voices_scratch,
                    emit,
                );

                if emit {
                    publish_rt_telemetry_block(
                        &shared,
                        sample_rate,
                        &peaks_scratch,
                        &spectra_scratch,
                        &voices_scratch,
                    );
                }

                let mut rec_snapshot = None;
                if let Ok(mut rec) = shared.recorder.try_lock() {
                    rec.process_io(&mut tmp_l[..frames], &mut tmp_r[..frames]);
                    if emit {
                        rec_snapshot = Some((
                            rec.recording,
                            rec.playing_back,
                            rec.recorded_secs(),
                            rec.playback_secs(),
                        ));
                    }
                }

                for i in 0..frames {
                    let base = i * channels;
                    if channels >= 2 {
                        data[base] = T::from_sample(tmp_l[i].clamp(-1.0, 1.0));
                        data[base + 1] = T::from_sample(tmp_r[i].clamp(-1.0, 1.0));
                        for ch in 2..channels {
                            data[base + ch] = T::from_sample(0.0);
                        }
                    } else if channels == 1 {
                        data[base] = T::from_sample((0.5 * (tmp_l[i] + tmp_r[i])).clamp(-1.0, 1.0));
                    }
                }

                if emit {
                    if let Ok(mut t) = shared.telemetry.try_lock() {
                        t.scopes.clone_from(&scopes_scratch);
                        t.spectra.clone_from(&spectra_scratch);
                        t.peaks.clone_from(&peaks_scratch);
                        t.input_peaks.clone_from(&in_peaks_scratch);
                        t.active_voices.clone_from(&voices_scratch);
                        if let Some((r, p, rsec, psec)) = rec_snapshot {
                            t.recording = r;
                            t.playing_back = p;
                            t.recorded_secs = rsec;
                            t.playback_secs = psec;
                        }
                    }
                }
            },
            |err| eprintln!("Audio stream error: {}", err),
            None,
        )
        .map_err(|e| e.to_string())
}

fn publish_rt_telemetry_block(
    shared: &SharedBridge,
    sample_rate: u32,
    peaks: &HashMap<NodeId, (f32, f32)>,
    spectra: &HashMap<NodeId, Vec<f32>>,
    voices: &HashMap<NodeId, usize>,
) {
    let (peak_l, peak_r) = peaks
        .values()
        .copied()
        .fold((0.0f32, 0.0f32), |(al, ar), (l, r)| (al.max(l), ar.max(r)));
    let active_voices = voices.values().copied().sum::<usize>() as u32;
    let spec: &[f32] = spectra.values().next().map(|v| v.as_slice()).unwrap_or(&[]);
    let avg = |s: &[f32]| -> f32 {
        if s.is_empty() {
            0.0
        } else {
            s.iter().sum::<f32>() / s.len() as f32
        }
    };
    let n = spec.len();
    let bass = if n >= 8 { avg(&spec[0..8]) } else { 0.0 };
    let mid = if n >= 24 { avg(&spec[8..24]) } else { 0.0 };
    let high = if n > 24 { avg(&spec[24..n]) } else { 0.0 };
    let step = shared.seq_step_atomic.load(Ordering::Relaxed);
    shared.rt_sync.publish_telemetry(
        sample_rate,
        active_voices,
        peak_l,
        peak_r,
        bass,
        mid,
        high,
        step,
        spec,
    );
}

/// Metadata for an automatable DAW plugin parameter discovered automatically from
/// any `Knob` or `Slider` node in a schematic.
#[derive(Debug, Clone)]
pub struct PluginParamSpec {
    pub id: u32,
    pub node_id: NodeId,
    pub name: String,
    pub unit: String,
    pub min: f64,
    pub max: f64,
    pub default_value: f64,
}

/// Host-driven DSP runtime for DAW audio plugins (CLAP / VST3).
/// Drives `AudioProcessor` directly inside a host's real-time audio `process()` callback
/// without opening an OS `cpal` stream.
pub struct PluginAudioRuntime {
    pub schematic: Schematic,
    proc: AudioProcessor,
    sample_rate: f32,
    params: Vec<PluginParamSpec>,
    dirty: bool,
    scopes: HashMap<NodeId, Vec<f32>>,
    spectra: HashMap<NodeId, Vec<f32>>,
    peaks: HashMap<NodeId, (f32, f32)>,
    in_peaks: HashMap<NodeId, f32>,
    voices: HashMap<NodeId, usize>,
}

impl PluginAudioRuntime {
    pub fn new(mut schematic: Schematic, sample_rate: f32) -> Self {
        let params = discover_plugin_params(&schematic);
        crate::eval::evaluate_schematic(&mut schematic, 0.016);
        let mut proc = AudioProcessor::new(sample_rate.max(8000.0));
        proc.snapshot = compile_audio_snapshot(&schematic);
        Self {
            schematic,
            proc,
            sample_rate: sample_rate.max(8000.0),
            params,
            dirty: false,
            scopes: HashMap::new(),
            spectra: HashMap::new(),
            peaks: HashMap::new(),
            in_peaks: HashMap::new(),
            voices: HashMap::new(),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
        self.proc = AudioProcessor::new(self.sample_rate);
        self.proc.snapshot = compile_audio_snapshot(&self.schematic);
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn params(&self) -> &[PluginParamSpec] {
        &self.params
    }

    pub fn get_param(&self, param_id: u32) -> Option<f64> {
        let spec = self.params.iter().find(|p| p.id == param_id)?;
        let node = self.schematic.root.node(spec.node_id)?;
        match &node.kind {
            NodeKind::Knob { value, .. } | NodeKind::Slider { value, .. } => Some(*value),
            _ => None,
        }
    }

    pub fn set_param(&mut self, param_id: u32, val: f64) -> bool {
        let Some(spec) = self.params.iter().find(|p| p.id == param_id) else {
            return false;
        };
        let node_id = spec.node_id;
        if let Some(node) = self.schematic.root.node_mut(node_id) {
            match &mut node.kind {
                NodeKind::Knob { value, min, max, .. }
                | NodeKind::Slider { value, min, max } => {
                    *value = val.clamp(*min, *max);
                    self.dirty = true;
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    pub fn note_on(&mut self, key: u8) {
        let key = key.min(127);
        for n in &mut self.schematic.root.nodes {
            if let NodeKind::MidiKeyboard {
                held_notes,
                last_note,
                ..
            } = &mut n.kind
            {
                if !held_notes.contains(&key) {
                    held_notes.push(key);
                }
                *last_note = Some(key);
                self.dirty = true;
                break;
            }
        }
    }

    pub fn note_off(&mut self, key: u8) {
        let key = key.min(127);
        for n in &mut self.schematic.root.nodes {
            if let NodeKind::MidiKeyboard { held_notes, .. } = &mut n.kind {
                held_notes.retain(|&k| k != key);
                self.dirty = true;
                break;
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        for n in &mut self.schematic.root.nodes {
            if let NodeKind::MidiKeyboard { held_notes, .. } = &mut n.kind {
                held_notes.clear();
                self.dirty = true;
            }
        }
    }

    /// Render one DAW audio block (planar stereo f32 outputs).
    pub fn process(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        let frames = out_l.len().min(out_r.len());
        if frames == 0 {
            return;
        }
        let has_active_seq = self.schematic.root.nodes.iter().any(|n| {
            matches!(
                n.kind,
                NodeKind::StepSequencer { playing: true, .. } | NodeKind::MidiArp { enabled: true, .. }
            )
        });
        if self.dirty || has_active_seq {
            let dt = frames as f64 / self.sample_rate as f64;
            crate::eval::evaluate_schematic(&mut self.schematic, dt);
            self.proc.snapshot = compile_audio_snapshot(&self.schematic);
            self.dirty = false;
        }
        self.proc.process_block(
            &mut out_l[..frames],
            &mut out_r[..frames],
            None,
            &mut self.scopes,
            &mut self.spectra,
            &mut self.peaks,
            &mut self.in_peaks,
            &mut self.voices,
            false,
        );
    }

    /// Serialize current DAW parameter values to JSON bytes for host project save.
    pub fn save_state_json(&self) -> Vec<u8> {
        let mut map = HashMap::<u32, f64>::new();
        for p in &self.params {
            if let Some(v) = self.get_param(p.id) {
                map.insert(p.id, v);
            }
        }
        serde_json::to_vec(&map).unwrap_or_default()
    }

    /// Restore DAW parameter values from JSON bytes on host project load.
    pub fn load_state_json(&mut self, bytes: &[u8]) -> bool {
        let Ok(map) = serde_json::from_slice::<HashMap<u32, f64>>(bytes) else {
            return false;
        };
        for (id, val) in map {
            self.set_param(id, val);
        }
        true
    }
}

fn discover_plugin_params(schematic: &Schematic) -> Vec<PluginParamSpec> {
    let mut out = Vec::new();
    for n in &schematic.root.nodes {
        match &n.kind {
            NodeKind::Knob {
                value,
                min,
                max,
                unit,
            } => {
                out.push(PluginParamSpec {
                    id: n.id as u32,
                    node_id: n.id,
                    name: n.label.clone(),
                    unit: unit.clone(),
                    min: *min,
                    max: *max,
                    default_value: *value,
                });
            }
            NodeKind::Slider { value, min, max } => {
                out.push(PluginParamSpec {
                    id: n.id as u32,
                    node_id: n.id,
                    name: n.label.clone(),
                    unit: String::new(),
                    min: *min,
                    max: *max,
                    default_value: *value,
                });
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{starter_poly_synth_demo, starter_synth_demo};
    use crate::eval::evaluate_schematic;

    #[test]
    fn synth_demo_produces_live_waveform_and_nonzero_audio() {
        let mut sc = starter_synth_demo();
        evaluate_schematic(&mut sc, 0.016);

        let snap = compile_audio_snapshot(&sc);
        assert!(snap.nodes.len() >= 4, "Expected compiled Blue audio nodes");

        let mut proc = AudioProcessor::new(48_000.0);
        proc.snapshot = snap;
        let mut out_l = vec![0.0f32; 512];
        let mut out_r = vec![0.0f32; 512];
        let mut scopes = HashMap::new();
        let mut spectra = HashMap::new();
        let mut peaks = HashMap::new();
        let mut in_peaks = HashMap::new();
        let mut voices = HashMap::new();
        proc.process_block(
            &mut out_l,
            &mut out_r,
            None,
            &mut scopes,
            &mut spectra,
            &mut peaks,
            &mut in_peaks,
            &mut voices,
            false,
        );
        proc.process_block(
            &mut out_l,
            &mut out_r,
            None,
            &mut scopes,
            &mut spectra,
            &mut peaks,
            &mut in_peaks,
            &mut voices,
            true,
        );

        let max_amp = out_l.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(max_amp > 0.01, "Expected audible signal, got peak {}", max_amp);
        assert!(!scopes.is_empty(), "Expected live oscilloscope trace");
    }

    #[test]
    fn poly_synth_plays_chord_with_adsr_and_fft_spectrum() {
        let mut sc = starter_poly_synth_demo();
        // Hold a C-major triad (C4=60, E4=64, G4=67) on the MIDI Keyboard node
        for n in &mut sc.root.nodes {
            if let NodeKind::MidiKeyboard { held_notes, .. } = &mut n.kind {
                *held_notes = vec![60, 64, 67];
            }
        }
        evaluate_schematic(&mut sc, 0.016);
        let snap = compile_audio_snapshot(&sc);

        let mut proc = AudioProcessor::new(48_000.0);
        proc.snapshot = snap;
        let mut out_l = vec![0.0f32; 512];
        let mut out_r = vec![0.0f32; 512];
        let mut scopes = HashMap::new();
        let mut spectra = HashMap::new();
        let mut peaks = HashMap::new();
        let mut in_peaks = HashMap::new();
        let mut voices = HashMap::new();
        for i in 0..4 {
            proc.process_block(
                &mut out_l,
                &mut out_r,
                None,
                &mut scopes,
                &mut spectra,
                &mut peaks,
                &mut in_peaks,
                &mut voices,
                i == 3,
            );
        }

        let max_amp = out_l.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(max_amp > 0.02, "Expected polyphonic chord audio, got {}", max_amp);
        assert!(
            voices.values().any(|&v| v == 3),
            "Expected 3 active voices for C-major triad, got {:?}",
            voices
        );
        let bars = spectra.values().next().expect("FFT spectrum bars");
        assert_eq!(bars.len(), SPECTRUM_BINS);
        assert!(bars.iter().any(|&b| b > 0.2), "Expected visible FFT peaks");
    }
}
