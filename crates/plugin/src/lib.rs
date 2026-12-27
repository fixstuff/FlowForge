//! Unified CLAP (.clap) + VST3 (.vst3) DAW audio plugin powered by `nih-plug` and `ff-engine`.
//!
//! When exported from Studio (`Export CLAP Plugin...` or `Export VST3 Plugin...`), the schematic
//! JSON is appended to the compiled shared library using `ff_engine::export_standalone_bundle`.
//! At plugin load time, this crate locates its own dynamic library path (via `dladdr` on Unix)
//! and boots `PluginAudioRuntime` directly from the embedded schematic — with ZERO docs inside!

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;

use ff_engine::brand::{APP_NAME, APP_VERSION};
use ff_engine::demo::starter_workstation_demo;
use ff_engine::{read_embedded_bundle, NodeKind, PluginAudioRuntime, Schematic};
use nih_plug::prelude::*;

/// Locate the filesystem path of THIS loaded `.clap` / `.vst3` shared library.
#[cfg(unix)]
fn current_module_path() -> Option<PathBuf> {
    use std::ffi::{c_char, c_int, c_void, CStr};

    #[repr(C)]
    struct DlInfo {
        dli_fname: *const c_char,
        dli_fbase: *mut c_void,
        dli_sname: *const c_char,
        dli_saddr: *mut c_void,
    }

    unsafe extern "C" {
        fn dladdr(addr: *const c_void, info: *mut DlInfo) -> c_int;
    }

    let mut info = DlInfo {
        dli_fname: std::ptr::null(),
        dli_fbase: std::ptr::null_mut(),
        dli_sname: std::ptr::null(),
        dli_saddr: std::ptr::null_mut(),
    };
    let ok = unsafe { dladdr(current_module_path as *const c_void, &mut info) };
    if ok != 0 && !info.dli_fname.is_null() {
        let s = unsafe { CStr::from_ptr(info.dli_fname) }.to_string_lossy();
        return Some(PathBuf::from(s.as_ref()));
    }
    None
}

#[cfg(windows)]
fn current_module_path() -> Option<PathBuf> {
    use std::ffi::{c_void, OsString};
    use std::os::windows::ffi::OsStringExt;

    const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;
    const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleExW(
            dw_flags: u32,
            lp_module_name: *const c_void,
            ph_module: *mut *mut c_void,
        ) -> i32;
        fn GetModuleFileNameW(h_module: *mut c_void, lp_filename: *mut u16, n_size: u32) -> u32;
    }

    let mut hmod: *mut c_void = std::ptr::null_mut();
    let ok = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            current_module_path as *const c_void,
            &mut hmod,
        )
    };
    if ok == 0 || hmod.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 1024];
    let len = unsafe { GetModuleFileNameW(hmod, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&buf[..len])))
}

#[cfg(not(any(unix, windows)))]
fn current_module_path() -> Option<PathBuf> {
    None
}

fn load_embedded_or_default_schematic() -> Schematic {
    if let Some(mod_path) = current_module_path() {
        if let Ok(Some(sc)) = read_embedded_bundle(&mod_path) {
            return sc;
        }
        // Fallback: sibling schematic.ffp inside a VST3 bundle
        if let Some(dir) = mod_path.parent() {
            let sidecar = dir.join("schematic.ffp");
            if sidecar.exists() {
                if let Ok(sc) = Schematic::load_from_file(&sidecar) {
                    return sc;
                }
            }
        }
    }
    starter_workstation_demo()
}

#[derive(Params)]
struct SynthPluginParams {
    #[id = "cutoff"]
    pub cutoff: FloatParam,
    #[id = "reso"]
    pub resonance: FloatParam,
    #[id = "drive"]
    pub drive: FloatParam,
    #[id = "attack"]
    pub attack_ms: FloatParam,
    #[id = "decay"]
    pub decay_ms: FloatParam,
    #[id = "sustain"]
    pub sustain: FloatParam,
    #[id = "release"]
    pub release_ms: FloatParam,
    #[id = "chorus"]
    pub chorus_mix: FloatParam,
    #[id = "delay"]
    pub delay_mix: FloatParam,
    #[id = "reverb"]
    pub reverb_mix: FloatParam,
    #[id = "gain"]
    pub master_gain: FloatParam,
    #[id = "macro1"]
    pub macro1: FloatParam,
    #[id = "macro2"]
    pub macro2: FloatParam,
    #[id = "macro3"]
    pub macro3: FloatParam,
    #[id = "macro4"]
    pub macro4: FloatParam,
    #[id = "override"]
    pub daw_override: BoolParam,
}

impl Default for SynthPluginParams {
    fn default() -> Self {
        Self {
            cutoff: FloatParam::new(
                "Filter Cutoff",
                2200.0,
                FloatRange::Skewed {
                    min: 80.0,
                    max: 14_000.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_unit(" Hz"),
            resonance: FloatParam::new(
                "Filter Resonance",
                0.28,
                FloatRange::Linear {
                    min: 0.0,
                    max: 0.92,
                },
            ),
            drive: FloatParam::new(
                "Drive",
                2.0,
                FloatRange::Linear {
                    min: 1.0,
                    max: 16.0,
                },
            ),
            attack_ms: FloatParam::new(
                "Amp Attack",
                12.0,
                FloatRange::Skewed {
                    min: 1.0,
                    max: 1500.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_unit(" ms"),
            decay_ms: FloatParam::new(
                "Amp Decay",
                220.0,
                FloatRange::Skewed {
                    min: 5.0,
                    max: 2500.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_unit(" ms"),
            sustain: FloatParam::new(
                "Amp Sustain",
                0.68,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            ),
            release_ms: FloatParam::new(
                "Amp Release",
                360.0,
                FloatRange::Skewed {
                    min: 10.0,
                    max: 3500.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_unit(" ms"),
            chorus_mix: FloatParam::new(
                "Chorus Mix",
                0.25,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            ),
            delay_mix: FloatParam::new(
                "Delay Mix",
                0.22,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            ),
            reverb_mix: FloatParam::new(
                "Reverb Mix",
                0.30,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            ),
            master_gain: FloatParam::new(
                "Master Gain",
                0.75,
                FloatRange::Linear { min: 0.0, max: 1.2 },
            ),
            macro1: FloatParam::new("Macro 1", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
            macro2: FloatParam::new("Macro 2", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
            macro3: FloatParam::new("Macro 3", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
            macro4: FloatParam::new("Macro 4", 0.5, FloatRange::Linear { min: 0.0, max: 1.0 }),
            daw_override: BoolParam::new("DAW Param Override", false),
        }
    }
}

pub struct SynthPlugin {
    params: Arc<SynthPluginParams>,
    runtime: PluginAudioRuntime,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    last_override: bool,
    last_vals: [f32; 11],
}

impl Default for SynthPlugin {
    fn default() -> Self {
        let sc = load_embedded_or_default_schematic();
        let runtime = PluginAudioRuntime::new(sc, 48_000.0);
        Self {
            params: Arc::new(SynthPluginParams::default()),
            runtime,
            buf_l: vec![0.0; 1024],
            buf_r: vec![0.0; 1024],
            last_override: false,
            last_vals: [f32::NAN; 11],
        }
    }
}

impl SynthPlugin {
    fn apply_daw_params_if_changed(&mut self) {
        let override_on = self.params.daw_override.value();
        let vals = [
            self.params.cutoff.value(),
            self.params.resonance.value(),
            self.params.drive.value(),
            self.params.attack_ms.value(),
            self.params.decay_ms.value(),
            self.params.sustain.value(),
            self.params.release_ms.value(),
            self.params.chorus_mix.value(),
            self.params.delay_mix.value(),
            self.params.reverb_mix.value(),
            self.params.master_gain.value(),
        ];

        // First call records baseline without overwriting exported schematic defaults;
        // once DAW automates any parameter or toggles override, apply live!
        if self.last_vals[0].is_nan() {
            self.last_vals = vals;
            self.last_override = override_on;
            return;
        }
        let changed = override_on != self.last_override
            || vals
                .iter()
                .zip(self.last_vals.iter())
                .any(|(a, b)| (a - b).abs() > 1e-4);
        if !changed && !override_on {
            return;
        }
        self.last_vals = vals;
        self.last_override = override_on;

        for n in &mut self.runtime.schematic.root.nodes {
            let lbl = n.label.to_ascii_lowercase();
            match &mut n.kind {
                NodeKind::Knob { value, min, max, .. } => {
                    if lbl.contains("cutoff") {
                        *value = (vals[0] as f64).clamp(*min, *max);
                    } else if lbl.contains("reso") {
                        *value = (vals[1] as f64).clamp(*min, *max);
                    } else if lbl.contains("drive") {
                        *value = (vals[2] as f64).clamp(*min, *max);
                    } else if lbl.contains("reverb") {
                        *value = (vals[9] as f64).clamp(*min, *max);
                    } else if lbl.contains("delay") {
                        *value = (vals[8] as f64).clamp(*min, *max);
                    }
                }
                NodeKind::PolyFilter {
                    cutoff_hz,
                    resonance,
                    ..
                }
                | NodeKind::AudioFilter {
                    cutoff_hz,
                    resonance,
                    ..
                } => {
                    *cutoff_hz = vals[0] as f64;
                    *resonance = vals[1] as f64;
                }
                NodeKind::AudioDrive { drive, .. } => *drive = vals[2] as f64,
                NodeKind::PolyAdsr {
                    attack_ms,
                    decay_ms,
                    sustain,
                    release_ms,
                } => {
                    *attack_ms = vals[3] as f64;
                    *decay_ms = vals[4] as f64;
                    *sustain = vals[5] as f64;
                    *release_ms = vals[6] as f64;
                }
                NodeKind::AudioChorus { mix, .. } => *mix = vals[7] as f64,
                NodeKind::AudioDelay { mix, .. } => *mix = vals[8] as f64,
                NodeKind::AudioReverb { mix, .. } => *mix = vals[9] as f64,
                NodeKind::AudioOut { gain, .. } => *gain = vals[10] as f64,
                _ => {}
            }
        }
        self.runtime.mark_dirty();
    }
}

impl Plugin for SynthPlugin {
    const NAME: &'static str = APP_NAME;
    const VENDOR: &'static str = APP_NAME;
    const URL: &'static str = "https://github.com/";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = APP_VERSION;

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];

    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn initialize(
        &mut self,
        _audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl InitContext<Self>,
    ) -> bool {
        self.runtime.set_sample_rate(buffer_config.sample_rate);
        let max_s = buffer_config.max_buffer_size as usize;
        if self.buf_l.len() < max_s {
            self.buf_l.resize(max_s, 0.0);
            self.buf_r.resize(max_s, 0.0);
        }
        true
    }

    fn reset(&mut self) {
        self.runtime.all_notes_off();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        while let Some(event) = context.next_event() {
            match event {
                NoteEvent::NoteOn { note, .. } => self.runtime.note_on(note),
                NoteEvent::NoteOff { note, .. } => self.runtime.note_off(note),
                NoteEvent::Choke { note, .. } => self.runtime.note_off(note),
                NoteEvent::MidiCC { cc, value, .. } => {
                    // Live MIDI CC 74=Cutoff, 71=Resonance, 91=Reverb, 94=Drive
                    let mut touched = false;
                    for n in &mut self.runtime.schematic.root.nodes {
                        let lbl = n.label.to_ascii_lowercase();
                        if cc == 74 && lbl.contains("cutoff") {
                            if let NodeKind::Knob { value: v, min, max, .. } = &mut n.kind {
                                *v = *min + (*max - *min) * value as f64;
                                touched = true;
                            }
                        } else if cc == 71 && lbl.contains("reso") {
                            if let NodeKind::Knob { value: v, min, max, .. } = &mut n.kind {
                                *v = *min + (*max - *min) * value as f64;
                                touched = true;
                            }
                        } else if cc == 91 && lbl.contains("reverb") {
                            if let NodeKind::Knob { value: v, min, max, .. } = &mut n.kind {
                                *v = *min + (*max - *min) * value as f64;
                                touched = true;
                            }
                        } else if cc == 94 && lbl.contains("drive") {
                            if let NodeKind::Knob { value: v, min, max, .. } = &mut n.kind {
                                *v = *min + (*max - *min) * value as f64;
                                touched = true;
                            }
                        }
                    }
                    if touched {
                        self.runtime.mark_dirty();
                    }
                }
                _ => {}
            }
        }

        self.apply_daw_params_if_changed();

        let frames = buffer.samples();
        if self.buf_l.len() < frames {
            self.buf_l.resize(frames, 0.0);
            self.buf_r.resize(frames, 0.0);
        }
        self.runtime
            .process(&mut self.buf_l[..frames], &mut self.buf_r[..frames]);

        let out = buffer.as_slice();
        if out.len() >= 2 {
            out[0][..frames].copy_from_slice(&self.buf_l[..frames]);
            out[1][..frames].copy_from_slice(&self.buf_r[..frames]);
        } else if out.len() == 1 {
            for i in 0..frames {
                out[0][i] = 0.5 * (self.buf_l[i] + self.buf_r[i]);
            }
        }

        ProcessStatus::Normal
    }
}

impl ClapPlugin for SynthPlugin {
    const CLAP_ID: &'static str = "org.ffstudio.synth";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("Modular Polyphonic Audio Synthesizer");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::Instrument,
        ClapFeature::Synthesizer,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for SynthPlugin {
    const VST3_CLASS_ID: [u8; 16] = *b"FFSynthPlugin001";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Instrument,
        Vst3SubCategory::Synth,
        Vst3SubCategory::Stereo,
    ];
}

nih_export_clap!(SynthPlugin);
nih_export_vst3!(SynthPlugin);
