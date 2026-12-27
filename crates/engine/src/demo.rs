use std::collections::HashMap;

use crate::audio::{DriveMode, FilterMode, OscWave};
use crate::graph::{
    make_node, make_seq_buffers, Module, NodeKind, PresetEntry, PresetVal, Schematic, Vec2,
};
use crate::types::PinType;

/// Built-in always-live starter schematic inspired by an inclinometer bench tool:
/// - Knob (Tilt) -> Sub-Module (Angle Scaler) -> Bar Meter + Float Probe + Lua Vector Dial Gauge
/// - Toggle (Auto Poll) + EditBox (Poll Rate ms) -> Pulser -> Scan Counter + Blink LED
pub fn starter_inclinometer_demo() -> Schematic {
    let mut sc = Schematic::new("Inclinometer Bench Demo");
    let m = &mut sc.root;
    m.panel_size = Vec2::new(660.0, 400.0);

    // 1. Live Tilt Knob (0..1)
    let mut knob = make_node(
        NodeKind::Knob {
            value: 0.68,
            min: 0.0,
            max: 1.0,
            unit: "".into(),
        },
        "Tilt Input",
        Vec2::new(40.0, 60.0),
    );
    knob.panel_pos = Vec2::new(32.0, 68.0);
    let knob_id = m.add_node(knob);

    // 2. Nested Sub-Module: scales 0..1 to -45..+45 deg AND builds a Modbus-style hex preview!
    let mut scaler_mod = Module::new("Angle Scaler");
    scaler_mod.panel_size = Vec2::new(320.0, 180.0);
    let mi = scaler_mod.add_node(make_node(
        NodeKind::ModuleIn {
            port_name: "norm".into(),
            ty: PinType::Float,
        },
        "Norm In",
        Vec2::new(40.0, 120.0),
    ));
    let map = scaler_mod.add_node(make_node(
        NodeKind::MapRange {
            in_min: 0.0,
            in_max: 1.0,
            out_min: -45.0,
            out_max: 45.0,
        },
        "To Degrees",
        Vec2::new(200.0, 112.0),
    ));
    let mut probe_deg = make_node(NodeKind::WatchFloat, "Deg Probe", Vec2::new(380.0, 120.0));
    probe_deg.show_on_panel = false;
    let probe_id = scaler_mod.add_node(probe_deg);
    let mo = scaler_mod.add_node(make_node(
        NodeKind::ModuleOut {
            port_name: "deg".into(),
            ty: PinType::Float,
        },
        "Deg Out",
        Vec2::new(540.0, 120.0),
    ));
    let _ = scaler_mod.connect(mi, 0, map, 0);
    let _ = scaler_mod.connect(map, 0, probe_id, 0);
    let _ = scaler_mod.connect(probe_id, 0, mo, 0);

    let mut sub = make_node(
        NodeKind::SubModule {
            module: Box::new(scaler_mod),
        },
        "Angle Scaler",
        Vec2::new(190.0, 56.0),
    );
    sub.show_on_panel = false;
    let sub_id = m.add_node(sub);

    // 3. Inline Float Probe + Bipolar Bar Meter
    let watch_deg = m.add_node(make_node(
        NodeKind::WatchFloat,
        "Angle (deg)",
        Vec2::new(420.0, 44.0),
    ));

    let mut meter = make_node(
        NodeKind::BarMeter {
            min: -45.0,
            max: 45.0,
            bipolar: true,
        },
        "Tilt Meter",
        Vec2::new(580.0, 32.0),
    );
    meter.panel_pos = Vec2::new(148.0, 68.0);
    let meter_id = m.add_node(meter);

    // 4. Inline Lua 5.4 Script Card — computes Modbus-style CRC-16 frame AND draws a live inclinometer horizon dial!
    let lua_code = r##"-- Live Lua 5.4: angle + Modbus RTU hex frame + vector dial
local deg = tonumber(inp[1]) or 0.0
local raw = math.floor((deg + 45.0) * 100.0) & 0xFFFF
local frame = string.format("03030000%04X", raw)
watch("angle", string.format("%+.1f deg", deg))
watch("frame", frame)
out[1] = frame

function draw(v)
  v:clear("#0e1926")
  v:round_rect(8, 8, 224, 184, 10, "#1c334d", false, 2)
  local cx, cy, r = 120, 104, 66
  v:circle(cx, cy, r, "#142436", true, 1)
  v:circle(cx, cy, r, "#3a6894", false, 2)
  v:arc(cx, cy, r - 6, -135, -45, 4, "#29527a")

  -- Horizon needle rotated by tilt angle
  local rad = math.rad(deg)
  local dx = math.cos(rad) * (r - 12)
  local dy = math.sin(rad) * (r - 12)
  v:line(cx - dx, cy - dy, cx + dx, cy + dy, 3.5, "#38e06c")
  v:circle(cx, cy, 5, "#f0c846", true, 1)

  v:text(cx, 24, "INCLINOMETER", 12, "#8eb4d6", true)
  v:text(cx, 178, string.format("%+.1f deg", deg), 16, "#e8f2fc", true)
end
"##;
    let lua_id = m.add_node(make_node(
        NodeKind::LuaCard {
            code: lua_code.into(),
            enabled: true,
            in_count: 1,
            out_count: 1,
            has_view: true,
            last_error: None,
            watches: Vec::new(),
        },
        "Inclinometer Lua",
        Vec2::new(410.0, 210.0),
    ));

    // 5. Display Window (receives yellow View wire from Lua Card!)
    let mut disp = make_node(
        NodeKind::DisplayWindow {
            width: 240.0,
            height: 200.0,
        },
        "Live Horizon",
        Vec2::new(820.0, 180.0),
    );
    disp.panel_pos = Vec2::new(252.0, 68.0);
    let disp_id = m.add_node(disp);

    // 6. Live Hex Frame String Probe
    let watch_hex = m.add_node(make_node(
        NodeKind::WatchString,
        "TX Hex Frame",
        Vec2::new(820.0, 410.0),
    ));

    // 7. Auto Poll Toggle + Poll Rate EditBox -> Pulser -> Scan Counter + LED
    let mut title_lbl = make_node(
        NodeKind::Label {
            text: "Inclinometer Bench Tool".into(),
            font_size: 18.0,
        },
        "Header",
        Vec2::new(40.0, 450.0),
    );
    title_lbl.panel_pos = Vec2::new(28.0, 16.0);
    title_lbl.size = Vec2::new(280.0, 48.0);
    let _ = m.add_node(title_lbl);

    let mut poll_tog = make_node(NodeKind::Toggle { state: true }, "Auto Poll", Vec2::new(40.0, 230.0));
    poll_tog.panel_pos = Vec2::new(32.0, 200.0);
    let poll_tog_id = m.add_node(poll_tog);

    let mut rate_box = make_node(
        NodeKind::EditBox {
            text: "250".into(),
        },
        "Poll ms",
        Vec2::new(40.0, 315.0),
    );
    rate_box.panel_pos = Vec2::new(32.0, 278.0);
    let rate_box_id = m.add_node(rate_box);

    let pulser_id = m.add_node(make_node(
        NodeKind::Pulser {
            interval_ms: 250.0,
            enabled: true,
            accum_ms: 0.0,
            pulse_count: 0,
            blink_ms: 0.0,
        },
        "Pulser",
        Vec2::new(220.0, 265.0),
    ));

    let mut counter = make_node(
        NodeKind::TriggerCounter {
            count: 0,
            last_trig: 0,
        },
        "Scan Counter",
        Vec2::new(220.0, 365.0),
    );
    counter.panel_pos = Vec2::new(252.0, 290.0);
    let counter_id = m.add_node(counter);

    let mut led = make_node(
        NodeKind::Led {
            color_on: "#38e06c".into(),
        },
        "TX Blink",
        Vec2::new(580.0, 440.0),
    );
    led.panel_pos = Vec2::new(402.0, 290.0);
    let led_id = m.add_node(led);

    // Wire everything together!
    let _ = m.connect(knob_id, 0, sub_id, 0);
    let _ = m.connect(sub_id, 0, watch_deg, 0);
    let _ = m.connect(watch_deg, 0, meter_id, 0);
    let _ = m.connect(sub_id, 0, lua_id, 0);
    let _ = m.connect(lua_id, 0, disp_id, 0);
    let _ = m.connect(lua_id, 1, watch_hex, 0);

    let _ = m.connect(rate_box_id, 1, pulser_id, 0);
    let _ = m.connect(poll_tog_id, 0, pulser_id, 1);
    let _ = m.connect(pulser_id, 0, counter_id, 0);
    let _ = m.connect(pulser_id, 1, led_id, 0);

    sc
}

/// Built-in always-live Blue Audio DSP Synth Demo:
/// - Pitch Knob + Detuned Sub Osc -> Audio Mixer -> Resonant SVF Filter (Cutoff + Res Knobs + LFO sweep)
///   -> Echo Delay -> Live Oscilloscope -> Stereo Audio Out (starts softly at 0.20 gain with Mute button).
pub fn starter_synth_demo() -> Schematic {
    let mut sc = Schematic::new("Live Audio Synth Demo");
    let m = &mut sc.root;
    m.panel_size = Vec2::new(720.0, 390.0);

    let mut hdr = make_node(
        NodeKind::Label {
            text: "Analog-Style Live Synth (48 kHz Blue DSP)".into(),
            font_size: 17.0,
        },
        "Header",
        Vec2::new(40.0, 20.0),
    );
    hdr.panel_pos = Vec2::new(24.0, 14.0);
    hdr.size = Vec2::new(420.0, 44.0);
    let _ = m.add_node(hdr);

    // Pitch knob (55..660 Hz)
    let mut pitch = make_node(
        NodeKind::Knob {
            value: 146.8,
            min: 55.0,
            max: 660.0,
            unit: "Hz".into(),
        },
        "Pitch",
        Vec2::new(40.0, 96.0),
    );
    pitch.panel_pos = Vec2::new(28.0, 74.0);
    let pitch_id = m.add_node(pitch);

    // Sub-osc detune multiplier (0.505 = fat detuned octave down!)
    let mut sub_ratio = make_node(
        NodeKind::EditBox {
            text: "0.504".into(),
        },
        "Sub Ratio",
        Vec2::new(40.0, 218.0),
    );
    sub_ratio.show_on_panel = false;
    let sub_ratio_id = m.add_node(sub_ratio);

    let mul_sub = m.add_node(make_node(NodeKind::Mul, "Sub Freq", Vec2::new(210.0, 218.0)));

    // Two oscillators
    let osc1_id = m.add_node(make_node(
        NodeKind::AudioOsc {
            waveform: OscWave::Saw,
            freq: 146.8,
            gain: 0.50,
        },
        "Osc 1 (Main)",
        Vec2::new(210.0, 92.0),
    ));
    let osc2_id = m.add_node(make_node(
        NodeKind::AudioOsc {
            waveform: OscWave::Square,
            freq: 74.0,
            gain: 0.35,
        },
        "Osc 2 (Sub)",
        Vec2::new(330.0, 208.0),
    ));

    // Mixer
    let mix_id = m.add_node(make_node(NodeKind::AudioMixer, "Osc Mix", Vec2::new(405.0, 96.0)));

    // Filter Cutoff knob + Resonance knob + LFO modulation
    let mut lfo_rate = make_node(
        NodeKind::Knob {
            value: 0.45,
            min: 0.05,
            max: 8.0,
            unit: "Hz".into(),
        },
        "LFO Rate",
        Vec2::new(40.0, 310.0),
    );
    lfo_rate.panel_pos = Vec2::new(136.0, 74.0);
    let lfo_rate_id = m.add_node(lfo_rate);

    let mut cutoff_base = make_node(
        NodeKind::Knob {
            value: 950.0,
            min: 120.0,
            max: 5500.0,
            unit: "Hz".into(),
        },
        "Cutoff",
        Vec2::new(150.0, 310.0),
    );
    cutoff_base.panel_pos = Vec2::new(244.0, 74.0);
    let cutoff_base_id = m.add_node(cutoff_base);

    let mut res_knob = make_node(
        NodeKind::Knob {
            value: 0.58,
            min: 0.0,
            max: 0.92,
            unit: "Q".into(),
        },
        "Resonance",
        Vec2::new(260.0, 310.0),
    );
    res_knob.panel_pos = Vec2::new(352.0, 74.0);
    let res_id = m.add_node(res_knob);

    let lfo_id = m.add_node(make_node(
        NodeKind::AudioLfo {
            waveform: OscWave::Sine,
            rate_hz: 0.45,
            depth: 480.0,
            offset: 950.0,
            phase: 0.0,
        },
        "Filter LFO",
        Vec2::new(380.0, 320.0),
    ));

    let svf_id = m.add_node(make_node(
        NodeKind::AudioFilter {
            mode: FilterMode::LowPass,
            cutoff_hz: 950.0,
            resonance: 0.58,
        },
        "SVF Filter",
        Vec2::new(560.0, 108.0),
    ));

    // Echo Delay
    let mut mix_knob = make_node(
        NodeKind::Knob {
            value: 0.28,
            min: 0.0,
            max: 0.85,
            unit: "".into(),
        },
        "Delay Mix",
        Vec2::new(560.0, 232.0),
    );
    mix_knob.panel_pos = Vec2::new(28.0, 204.0);
    let delay_mix_id = m.add_node(mix_knob);

    let delay_id = m.add_node(make_node(
        NodeKind::AudioDelay {
            delay_ms: 260.0,
            feedback: 0.36,
            mix: 0.28,
        },
        "Echo Delay",
        Vec2::new(750.0, 108.0),
    ));

    // Live Triggered Oscilloscope
    let mut scope = make_node(NodeKind::AudioScope, "Oscilloscope", Vec2::new(750.0, 240.0));
    scope.panel_pos = Vec2::new(146.0, 198.0);
    scope.size = Vec2::new(340.0, 168.0);
    let scope_id = m.add_node(scope);

    // Master Volume Knob + Audio Out (starts gentle at 0.18 gain)
    let mut vol_knob = make_node(
        NodeKind::Knob {
            value: 0.18,
            min: 0.0,
            max: 0.8,
            unit: "".into(),
        },
        "Master Vol",
        Vec2::new(1125.0, 240.0),
    );
    vol_knob.panel_pos = Vec2::new(514.0, 74.0);
    let vol_id = m.add_node(vol_knob);

    let mut out = make_node(
        NodeKind::AudioOut {
            gain: 0.18,
            muted: false,
        },
        "Audio Out",
        Vec2::new(1125.0, 108.0),
    );
    out.panel_pos = Vec2::new(514.0, 214.0);
    let out_id = m.add_node(out);

    // Wire Green controls + Blue audio signal chain!
    let _ = m.connect(pitch_id, 0, osc1_id, 0);
    let _ = m.connect(pitch_id, 0, mul_sub, 0);
    let _ = m.connect(sub_ratio_id, 1, mul_sub, 1);
    let _ = m.connect(mul_sub, 0, osc2_id, 0);

    let _ = m.connect(osc1_id, 0, mix_id, 0);
    let _ = m.connect(osc2_id, 0, mix_id, 1);

    let _ = m.connect(lfo_rate_id, 0, lfo_id, 0);
    let _ = m.connect(cutoff_base_id, 0, lfo_id, 2);
    let _ = m.connect(mix_id, 0, svf_id, 0);
    let _ = m.connect(lfo_id, 0, svf_id, 1);
    let _ = m.connect(res_id, 0, svf_id, 2);

    let _ = m.connect(svf_id, 0, delay_id, 0);
    let _ = m.connect(delay_mix_id, 0, delay_id, 3);
    let _ = m.connect(delay_id, 0, scope_id, 0);
    let _ = m.connect(scope_id, 0, out_id, 0);
    let _ = m.connect(vol_id, 0, out_id, 2);

    sc
}

/// Built-in 8-Voice Playable Polyphonic Synth Demo (Red MIDI -> White Poly -> Blue Mono):
/// - Play chords on your laptop keyboard (A W S E D F T G Y H U J K, Z/X octave) or click piano keys!
/// - Dual detuned 8-voice Poly Oscillators -> Poly Resonant Filter -> Poly ADSR -> Poly Combiner
///   -> Echo Delay -> Live Oscilloscope -> Real-Time 512-pt FFT Spectrum Analyzer -> Stereo Audio Out.
pub fn starter_poly_synth_demo() -> Schematic {
    let mut sc = Schematic::new("8-Voice Polyphonic Synth (64-Step Seq + ADSR + FFT)");
    let m = &mut sc.root;
    m.panel_size = Vec2::new(780.0, 672.0);

    let mut hdr = make_node(
        NodeKind::Label {
            text: "8-Voice Poly Synth — Hit PLAY on 64-Step Sequencer or Play Keys A..K".into(),
            font_size: 15.0,
        },
        "Header",
        Vec2::new(30.0, 14.0),
    );
    hdr.panel_pos = Vec2::new(24.0, 12.0);
    hdr.size = Vec2::new(560.0, 40.0);
    let _ = m.add_node(hdr);

    // 1. MIDI / PC Keyboard -> 64-Step (4-Bar) Sequencer
    let mut kbd = make_node(
        NodeKind::MidiKeyboard {
            octave: 4,
            pc_keys_enabled: true,
            held_notes: Vec::new(),
            last_note: Some(60),
        },
        "MIDI Keyboard",
        Vec2::new(30.0, 82.0),
    );
    kbd.panel_pos = Vec2::new(24.0, 344.0);
    kbd.size = Vec2::new(470.0, 118.0);
    let kbd_id = m.add_node(kbd);

    let (p_len, p_act, p_notes, p_acc) = make_seq_buffers(
        64,
        &[
            true, false, true, false, true, false, true, false,
            true, false, true, true, false, true, false, true,
        ],
        &[
            60, 60, 64, 60, 67, 60, 72, 67, 60, 60, 64, 67, 64, 72, 67, 64,
            57, 57, 60, 57, 64, 57, 69, 64, 57, 57, 60, 64, 60, 69, 64, 60,
            53, 53, 57, 53, 60, 53, 65, 60, 53, 53, 57, 60, 57, 65, 60, 57,
            55, 55, 59, 55, 62, 55, 67, 62, 55, 55, 59, 62, 67, 65, 62, 59,
        ],
    );
    let mut seq = make_node(
        NodeKind::StepSequencer {
            bpm: 120.0,
            playing: false,
            gate_ratio: 0.62,
            step_count: p_len,
            steps_active: p_act,
            steps_note: p_notes,
            steps_accent: p_acc,
            view_page: 0,
            current_step: 0,
            accum_ms: 0.0,
            step_trig_seq: 0,
            held_notes: Vec::new(),
        },
        "64-Step Sequencer",
        Vec2::new(30.0, 444.0),
    );
    seq.panel_pos = Vec2::new(24.0, 474.0);
    seq.size = Vec2::new(728.0, 182.0);
    let seq_id = m.add_node(seq);

    // 2. Dual Detuned 8-voice Poly Oscillators (Red MIDI -> White Poly)
    let osc1_id = m.add_node(make_node(
        NodeKind::PolyOsc {
            waveform: OscWave::Saw,
            semitones: 0.0,
            detune_cents: -7.0,
            gain: 0.45,
        },
        "Poly Osc 1",
        Vec2::new(550.0, 62.0),
    ));
    let osc2_id = m.add_node(make_node(
        NodeKind::PolyOsc {
            waveform: OscWave::Saw,
            semitones: 0.0,
            detune_cents: 7.0,
            gain: 0.42,
        },
        "Poly Osc 2 (+7c)",
        Vec2::new(550.0, 184.0),
    ));

    // 3. Filter Cutoff & Resonance knobs + Poly Filter
    let mut cutoff = make_node(
        NodeKind::Knob {
            value: 1450.0,
            min: 100.0,
            max: 7000.0,
            unit: "Hz".into(),
        },
        "Cutoff",
        Vec2::new(30.0, 232.0),
    );
    cutoff.panel_pos = Vec2::new(24.0, 64.0);
    let cutoff_id = m.add_node(cutoff);

    let mut res = make_node(
        NodeKind::Knob {
            value: 0.46,
            min: 0.0,
            max: 0.92,
            unit: "Q".into(),
        },
        "Resonance",
        Vec2::new(134.0, 232.0),
    );
    res.panel_pos = Vec2::new(124.0, 64.0);
    let res_id = m.add_node(res);

    let pfilt1_id = m.add_node(make_node(
        NodeKind::PolyFilter {
            mode: FilterMode::LowPass,
            cutoff_hz: 1450.0,
            resonance: 0.46,
            env_amt_hz: 1800.0,
        },
        "Poly Filter 1",
        Vec2::new(760.0, 62.0),
    ));
    let pfilt2_id = m.add_node(make_node(
        NodeKind::PolyFilter {
            mode: FilterMode::LowPass,
            cutoff_hz: 1450.0,
            resonance: 0.46,
            env_amt_hz: 1800.0,
        },
        "Poly Filter 2",
        Vec2::new(760.0, 184.0),
    ));

    // 4. ADSR Knobs + Poly ADSR / VCA
    let mut atk = make_node(
        NodeKind::Knob {
            value: 18.0,
            min: 2.0,
            max: 1200.0,
            unit: "ms".into(),
        },
        "Attack",
        Vec2::new(240.0, 232.0),
    );
    atk.panel_pos = Vec2::new(236.0, 64.0);
    let atk_id = m.add_node(atk);

    let mut dec = make_node(
        NodeKind::Knob {
            value: 240.0,
            min: 10.0,
            max: 1800.0,
            unit: "ms".into(),
        },
        "Decay",
        Vec2::new(340.0, 232.0),
    );
    dec.panel_pos = Vec2::new(334.0, 64.0);
    let dec_id = m.add_node(dec);

    let mut sus = make_node(
        NodeKind::Knob {
            value: 0.62,
            min: 0.0,
            max: 1.0,
            unit: "".into(),
        },
        "Sustain",
        Vec2::new(240.0, 344.0),
    );
    sus.panel_pos = Vec2::new(432.0, 64.0);
    let sus_id = m.add_node(sus);

    let mut rel = make_node(
        NodeKind::Knob {
            value: 420.0,
            min: 15.0,
            max: 2500.0,
            unit: "ms".into(),
        },
        "Release",
        Vec2::new(340.0, 344.0),
    );
    rel.panel_pos = Vec2::new(530.0, 64.0);
    let rel_id = m.add_node(rel);

    let mut adsr1 = make_node(
        NodeKind::PolyAdsr {
            attack_ms: 18.0,
            decay_ms: 240.0,
            sustain: 0.62,
            release_ms: 420.0,
        },
        "ADSR Env 1",
        Vec2::new(970.0, 52.0),
    );
    adsr1.panel_pos = Vec2::new(512.0, 344.0);
    adsr1.size = Vec2::new(240.0, 118.0);
    let adsr1_id = m.add_node(adsr1);

    let mut adsr2 = make_node(
        NodeKind::PolyAdsr {
            attack_ms: 18.0,
            decay_ms: 240.0,
            sustain: 0.62,
            release_ms: 420.0,
        },
        "ADSR Env 2",
        Vec2::new(970.0, 198.0),
    );
    adsr2.show_on_panel = false;
    let adsr2_id = m.add_node(adsr2);

    // 5. Poly Combiner (White 8v -> Blue Mono)
    let comb_id = m.add_node(make_node(
        NodeKind::PolyCombiner { gain: 0.38 },
        "Poly -> Mono",
        Vec2::new(1245.0, 124.0),
    ));

    // 6. Echo Delay -> Oscilloscope -> FFT Spectrum -> Audio Out
    let delay_id = m.add_node(make_node(
        NodeKind::AudioDelay {
            delay_ms: 290.0,
            feedback: 0.32,
            mix: 0.24,
        },
        "Echo Delay",
        Vec2::new(550.0, 340.0),
    ));

    let mut scope = make_node(NodeKind::AudioScope, "Oscilloscope", Vec2::new(735.0, 340.0));
    scope.panel_pos = Vec2::new(24.0, 178.0);
    scope.size = Vec2::new(270.0, 150.0);
    let scope_id = m.add_node(scope);

    let mut spec = make_node(
        NodeKind::AudioSpectrum,
        "FFT Spectrum",
        Vec2::new(1030.0, 340.0),
    );
    spec.panel_pos = Vec2::new(310.0, 178.0);
    spec.size = Vec2::new(280.0, 150.0);
    let spec_id = m.add_node(spec);

    let mut vol = make_node(
        NodeKind::Knob {
            value: 0.45,
            min: 0.0,
            max: 1.0,
            unit: "".into(),
        },
        "Master Vol",
        Vec2::new(30.0, 344.0),
    );
    vol.panel_pos = Vec2::new(638.0, 64.0);
    let vol_id = m.add_node(vol);

    let mut out = make_node(
        NodeKind::AudioOut {
            gain: 0.45,
            muted: false,
        },
        "Audio Out",
        Vec2::new(1340.0, 352.0),
    );
    out.panel_pos = Vec2::new(606.0, 206.0);
    let out_id = m.add_node(out);

    // Wire Red MIDI: Keyboard -> 64-Step Sequencer -> Poly Osc / Poly Filter / Poly ADSR
    let _ = m.connect(kbd_id, 0, seq_id, 0);
    let _ = m.connect(seq_id, 0, osc1_id, 0);
    let _ = m.connect(seq_id, 0, osc2_id, 0);
    let _ = m.connect(seq_id, 0, pfilt1_id, 3);
    let _ = m.connect(seq_id, 0, pfilt2_id, 3);
    let _ = m.connect(seq_id, 0, adsr1_id, 1);
    let _ = m.connect(seq_id, 0, adsr2_id, 1);

    // Wire Green filter & ADSR controls
    let _ = m.connect(cutoff_id, 0, pfilt1_id, 1);
    let _ = m.connect(cutoff_id, 0, pfilt2_id, 1);
    let _ = m.connect(res_id, 0, pfilt1_id, 2);
    let _ = m.connect(res_id, 0, pfilt2_id, 2);

    for target_adsr in [adsr1_id, adsr2_id] {
        let _ = m.connect(atk_id, 0, target_adsr, 2);
        let _ = m.connect(dec_id, 0, target_adsr, 3);
        let _ = m.connect(sus_id, 0, target_adsr, 4);
        let _ = m.connect(rel_id, 0, target_adsr, 5);
    }

    // Wire White Poly chain -> PolyCombiner
    let _ = m.connect(osc1_id, 0, pfilt1_id, 0);
    let _ = m.connect(osc2_id, 0, pfilt2_id, 0);
    let _ = m.connect(pfilt1_id, 0, adsr1_id, 0);
    let _ = m.connect(pfilt2_id, 0, adsr2_id, 0);
    let _ = m.connect(adsr1_id, 0, comb_id, 0);
    let _ = m.connect(adsr2_id, 0, comb_id, 1);

    // Wire Blue Mono output chain -> Delay -> Oscilloscope -> FFT Spectrum -> Audio Out
    let _ = m.connect(comb_id, 0, delay_id, 0);
    let _ = m.connect(delay_id, 0, scope_id, 0);
    let _ = m.connect(scope_id, 0, spec_id, 0);
    let _ = m.connect(spec_id, 0, out_id, 0);
    let _ = m.connect(vol_id, 0, out_id, 2);

    sc
}

/// Built-in Field Commissioning Bench Tool Demo (Serial COM + TCP Loopback + Hex Log + ControlForge Bridge):
/// - Real live TCP Client <-> TCP Server Echo loopback on 127.0.0.1:5302 sending real Modbus RTU hex frames!
/// - Real Serial COM port block ready for USB-RS485 adapters (38400 baud, Hex mode, live OS port list).
/// - Live Lua 5.4 CRC-16 Modbus RTU frame builder + live Hex Replies Log + ControlForge Live Tag Bridge.
pub fn starter_bench_io_demo() -> Schematic {
    let mut sc = Schematic::new("Field Bench I/O Tool (Serial + TCP + ControlForge)");
    let m = &mut sc.root;
    m.panel_size = Vec2::new(780.0, 470.0);

    let mut hdr = make_node(
        NodeKind::Label {
            text: "Field Commissioning Bench Tool — Serial COM + TCP + ControlForge".into(),
            font_size: 15.5,
        },
        "Header",
        Vec2::new(30.0, 14.0),
    );
    hdr.panel_pos = Vec2::new(24.0, 12.0);
    hdr.size = Vec2::new(560.0, 38.0);
    let _ = m.add_node(hdr);

    // 1. Command Dropdown + Slave Address EditBox + Poll Rate + Auto Poll Toggle + Send Once Button
    let mut cmd_dd = make_node(
        NodeKind::Dropdown {
            options: vec![
                "Read X Angle (FC03)".into(),
                "Read Y Angle (FC03)".into(),
                "Read Status (FC04)".into(),
            ],
            selected: 0,
        },
        "Command",
        Vec2::new(30.0, 74.0),
    );
    cmd_dd.panel_pos = Vec2::new(24.0, 62.0);
    cmd_dd.size = Vec2::new(190.0, 52.0);
    let cmd_id = m.add_node(cmd_dd);

    let mut addr_box = make_node(
        NodeKind::EditBox { text: "3".into() },
        "Slave Addr",
        Vec2::new(30.0, 144.0),
    );
    addr_box.panel_pos = Vec2::new(230.0, 62.0);
    addr_box.size = Vec2::new(112.0, 52.0);
    let addr_id = m.add_node(addr_box);

    let mut poll_tog = make_node(
        NodeKind::Toggle { state: true },
        "Auto Poll",
        Vec2::new(30.0, 214.0),
    );
    poll_tog.panel_pos = Vec2::new(358.0, 62.0);
    let poll_tog_id = m.add_node(poll_tog);

    let mut rate_box = make_node(
        NodeKind::EditBox {
            text: "500".into(),
        },
        "Poll ms",
        Vec2::new(30.0, 288.0),
    );
    rate_box.panel_pos = Vec2::new(458.0, 62.0);
    rate_box.size = Vec2::new(98.0, 52.0);
    let rate_id = m.add_node(rate_box);

    let pulser_id = m.add_node(make_node(
        NodeKind::Pulser {
            interval_ms: 500.0,
            enabled: true,
            accum_ms: 0.0,
            pulse_count: 0,
            blink_ms: 0.0,
        },
        "Poll Timer",
        Vec2::new(250.0, 240.0),
    ));

    // 2. Lua 5.4 Modbus RTU CRC-16 Frame Builder!
    let lua_crc = r##"-- Modbus RTU Frame + Real CRC-16 (0xA001)
local cmd = math.floor(tonumber(inp[1]) or 0)
local slave = (math.floor(tonumber(inp[2]) or 3)) & 0xFF
local fc = (cmd == 2) and 0x04 or 0x03
local reg = (cmd == 1) and 0x0002 or 0x0000
local bytes = { slave, fc, (reg >> 8) & 0xFF, reg & 0xFF, 0x00, 0x02 }

local crc = 0xFFFF
for _, b in ipairs(bytes) do
  crc = crc ~ b
  for _ = 1, 8 do
    if (crc & 1) ~= 0 then crc = (crc >> 1) ~ 0xA001 else crc = crc >> 1 end
  end
end
bytes[7] = crc & 0xFF
bytes[8] = (crc >> 8) & 0xFF

local hex = ""
for _, b in ipairs(bytes) do hex = hex .. string.format("%02X", b) end
watch("crc16", string.format("0x%04X", crc))
watch("tx", hex)
out[1] = hex
"##;
    let mut lua_node = make_node(
        NodeKind::LuaCard {
            code: lua_crc.into(),
            enabled: true,
            in_count: 2,
            out_count: 1,
            has_view: false,
            last_error: None,
            watches: Vec::new(),
        },
        "Modbus CRC-16 Lua",
        Vec2::new(250.0, 62.0),
    );
    lua_node.size = Vec2::new(320.0, 162.0);
    let lua_id = m.add_node(lua_node);

    // 3. Live TX Hex Frame Probe
    let tx_probe = m.add_node(make_node(
        NodeKind::WatchString,
        "TX Frame (Hex)",
        Vec2::new(620.0, 62.0),
    ));

    // 4. Live TCP Client (connected to local Echo Server on 5302 so it works immediately!)
    let mut tcp_cli = make_node(
        NodeKind::TcpClient {
            host: "127.0.0.1".into(),
            port: 5302,
            open: true,
            hex_mode: true,
            connected: false,
            last_error: None,
        },
        "TCP Client (Live)",
        Vec2::new(620.0, 128.0),
    );
    tcp_cli.panel_pos = Vec2::new(24.0, 132.0);
    let tcp_cli_id = m.add_node(tcp_cli);

    // 5. Local Echo TCP Server (simulates a bench device on 127.0.0.1:5302!)
    let tcp_srv_id = m.add_node(make_node(
        NodeKind::TcpServer {
            port: 5302,
            listening: true,
            hex_mode: true,
            echo_mode: true,
            clients: 0,
            last_error: None,
        },
        "TCP Loopback Sim",
        Vec2::new(620.0, 294.0),
    ));

    // 6. Real Serial COM Port (closed by default; pick port & click OPEN when USB-RS485 is plugged in!)
    let mut ser = make_node(
        NodeKind::SerialPort {
            port_name: if cfg!(windows) {
                "COM8".into()
            } else {
                "/dev/ttyUSB0".into()
            },
            baud_rate: 38_400,
            open: false,
            hex_mode: true,
            connected: false,
            last_error: None,
        },
        "Serial COM (RS-485)",
        Vec2::new(250.0, 336.0),
    );
    ser.panel_pos = Vec2::new(24.0, 294.0);
    let ser_id = m.add_node(ser);

    // 7. Scan Counter + Hex Replies Log Terminal
    let mut counter = make_node(
        NodeKind::TriggerCounter {
            count: 0,
            last_trig: 0,
        },
        "RX Replies",
        Vec2::new(900.0, 62.0),
    );
    counter.panel_pos = Vec2::new(572.0, 62.0);
    let counter_id = m.add_node(counter);

    let mut hex_log = make_node(
        NodeKind::HexLog {
            max_lines: 120,
            lines: Vec::new(),
            last_trig: 0,
            last_clear_trig: 0,
            last_line_seen: String::new(),
        },
        "Live TX/RX Log",
        Vec2::new(900.0, 134.0),
    );
    hex_log.panel_pos = Vec2::new(264.0, 132.0);
    hex_log.size = Vec2::new(294.0, 310.0);
    let log_id = m.add_node(hex_log);

    // 8. ControlForge Live Tag Bridge (ready to enable against any local ControlForge instance!)
    let mut cf_tag = make_node(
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
        Vec2::new(1224.0, 134.0),
    );
    cf_tag.panel_pos = Vec2::new(572.0, 132.0);
    cf_tag.size = Vec2::new(190.0, 150.0);
    let _ = m.add_node(cf_tag);

    // Wire everything together!
    let _ = m.connect(cmd_id, 0, lua_id, 0);
    let _ = m.connect(addr_id, 1, lua_id, 1);
    let _ = m.connect(lua_id, 0, tx_probe, 0);

    let _ = m.connect(rate_id, 1, pulser_id, 0);
    let _ = m.connect(poll_tog_id, 0, pulser_id, 1);

    // Drive BOTH TCP Client and Serial COM with the live CRC-16 Modbus frame + Poll Timer!
    let _ = m.connect(tx_probe, 0, tcp_cli_id, 3);
    let _ = m.connect(pulser_id, 0, tcp_cli_id, 4);
    let _ = m.connect(tx_probe, 0, ser_id, 3);
    let _ = m.connect(pulser_id, 0, ser_id, 4);

    // Count RX replies & log live TX/RX lines!
    let _ = m.connect(tcp_cli_id, 2, counter_id, 0);
    let _ = m.connect(tcp_cli_id, 3, log_id, 0);
    let _ = m.connect(tcp_cli_id, 2, log_id, 1);

    // Keep server alive in schematic
    let _ = tcp_srv_id;

    sc
}

/// Flagship Acid & Poly Synth Workstation Demo:
/// - Interactive 16-Step Acid Sequencer (hit PLAY!) + 2-Octave Playable MIDI/PC Keyboard
/// - Wireless Preset Manager with 4 factory presets (Acid Squelch, Lush Warm Pad, West-Coast Fold, Deep Sub)
/// - Dual 8-Voice Poly Osc -> Poly SVF Filter -> Poly ADSR -> Poly Combiner
///   -> Analog Drive -> BBD Chorus -> Echo Delay -> Schroeder Reverb -> Oscilloscope + FFT Spectrum -> Audio Out.
pub fn starter_workstation_demo() -> Schematic {
    let mut sc = Schematic::new("Synth Workstation (Seq + FX + Wireless Presets)");
    let m = &mut sc.root;
    m.panel_size = Vec2::new(860.0, 608.0);

    let mut hdr = make_node(
        NodeKind::Label {
            text: "Poly Synth Workstation — Hit PLAY on Sequencer or Play Keys A..K".into(),
            font_size: 15.0,
        },
        "Header",
        Vec2::new(30.0, 12.0),
    );
    hdr.panel_pos = Vec2::new(22.0, 10.0);
    hdr.size = Vec2::new(560.0, 36.0);
    let _ = m.add_node(hdr);

    // Build 4-bar (64-step) evolving musical progressions from a 16-step motif + 4 bar chord shifts!
    let make_4bar = |motif_act: &[bool; 16], motif_notes: &[u8; 16], shifts: [i8; 4]| -> (Vec<bool>, Vec<u8>) {
        let mut act = Vec::with_capacity(64);
        let mut nts = Vec::with_capacity(64);
        for (bar, &sh) in shifts.iter().enumerate() {
            for i in 0..16 {
                act.push(motif_act[i]);
                let mut n = (motif_notes[i] as i16 + sh as i16).clamp(28, 96) as u8;
                if bar == 3 && i >= 12 {
                    n = n.saturating_add(2).min(96);
                }
                nts.push(n);
            }
        }
        (act, nts)
    };

    // 16 Handcrafted Factory Patches (sound + matching 4-bar 64-step progression & BPM!)
    #[allow(clippy::too_many_arguments)]
    let mk_preset = |name: &str,
                     cutoff: f64,
                     res: f64,
                     atk: f64,
                     dec: f64,
                     sus: f64,
                     rel: f64,
                     drv: f64,
                     chor: f64,
                     rev: f64,
                     w1: OscWave,
                     w2: OscWave,
                     fm: FilterMode,
                     dm: DriveMode,
                     bpm: f64,
                     motif_act: &[bool; 16],
                     motif_notes: &[u8; 16],
                     shifts: [i8; 4]|
     -> PresetEntry {
        let (seq_act, seq_notes) = make_4bar(motif_act, motif_notes, shifts);
        let mut p = HashMap::new();
        p.insert("Cutoff".into(), PresetVal::Float(cutoff));
        p.insert("Resonance".into(), PresetVal::Float(res));
        p.insert("Attack".into(), PresetVal::Float(atk));
        p.insert("Decay".into(), PresetVal::Float(dec));
        p.insert("Sustain".into(), PresetVal::Float(sus));
        p.insert("Release".into(), PresetVal::Float(rel));
        p.insert("Drive Amt".into(), PresetVal::Float(drv));
        p.insert("Chorus Mix".into(), PresetVal::Float(chor));
        p.insert("Reverb Mix".into(), PresetVal::Float(rev));
        p.insert("Poly Osc 1".into(), PresetVal::Wave(w1));
        p.insert("Poly Osc 2".into(), PresetVal::Wave(w2));
        p.insert("Poly Filter 1".into(), PresetVal::Filter(fm));
        p.insert("Poly Filter 2".into(), PresetVal::Filter(fm));
        p.insert("Analog Drive".into(), PresetVal::Drive(dm));
        p.insert(
            "64-Step Seq".into(),
            PresetVal::Seq {
                bpm,
                step_count: 64,
                active: seq_act,
                notes: seq_notes,
            },
        );
        PresetEntry {
            name: name.into(),
            params: p,
        }
    };

    const P_ACID: [bool; 16]   = [true, false, true, true, false, true, false, true, true, false, true, false, true, true, false, true];
    const P_ARP: [bool; 16]    = [true, true, true, true, true, true, true, true, true, true, true, true, true, true, true, true];
    const P_TECHNO: [bool; 16] = [true, true, false, true, true, false, true, false, true, true, false, true, true, false, true, false];
    const P_DUB: [bool; 16]    = [true, false, false, true, false, false, true, false, true, false, false, false, true, false, true, false];
    const P_PAD: [bool; 16]    = [true, false, false, false, true, false, false, false, true, false, false, false, true, false, false, false];
    const P_FUNK: [bool; 16]   = [true, false, true, false, false, true, true, false, true, false, false, true, false, true, true, false];

    let mut presets = make_node(
        NodeKind::PresetManager {
            presets: vec![
                mk_preset("Acid Starter",        1050.0, 0.68,   6.0, 160.0, 0.35,  180.0, 3.6, 0.20, 0.22, OscWave::Saw,      OscWave::Square,   FilterMode::LowPass,  DriveMode::Tube, 124.0, &P_ACID,   &[48,48,60,51,48,55,48,58, 48,48,55,51,60,58,55,51], [0, 0, -4, -2]),
                mk_preset("Super Saw Pad",       1650.0, 0.28, 320.0, 520.0, 0.78,  960.0, 1.4, 0.64, 0.62, OscWave::Saw,      OscWave::Saw,      FilterMode::LowPass,  DriveMode::Soft, 126.0, &P_PAD,    &[48,48,48,48,55,55,55,55, 53,53,53,53,58,58,58,58], [0, -4, -7, -2]),
                mk_preset("Classic 303 Squelch",  890.0, 0.84,   4.0, 130.0, 0.22,  140.0, 5.2, 0.14, 0.18, OscWave::Saw,      OscWave::Square,   FilterMode::LowPass,  DriveMode::Tube, 132.0, &P_ACID,   &[45,45,57,48,45,52,45,55, 45,45,52,50,57,55,52,48], [0, 0, 3, -2]),
                mk_preset("Dark Berlin Techno",   680.0, 0.74,   3.0, 115.0, 0.18,  110.0, 5.5, 0.10, 0.14, OscWave::Saw,      OscWave::Saw,      FilterMode::LowPass,  DriveMode::Tube, 134.0, &P_TECHNO, &[41,41,41,41,53,41,44,41, 41,41,41,48,46,41,44,41], [0, 0, 1, -2]),
                mk_preset("Deep Sub Dub",         420.0, 0.34,   8.0, 190.0, 0.74,  210.0, 2.2, 0.08, 0.26, OscWave::Sine,     OscWave::Square,   FilterMode::LowPass,  DriveMode::Soft, 118.0, &P_DUB,    &[36,36,36,39,36,36,43,36, 36,36,36,36,41,36,39,36], [0, 0, 5, 3]),
                mk_preset("80s Brass Stab",      2400.0, 0.36,  22.0, 280.0, 0.76,  260.0, 2.6, 0.44, 0.30, OscWave::Saw,      OscWave::Saw,      FilterMode::LowPass,  DriveMode::Tube, 116.0, &P_FUNK,   &[48,48,55,48,48,51,55,48, 53,53,53,58,53,55,58,53], [0, -4, -2, 0]),
                mk_preset("Synthwave Pluck Arp", 4200.0, 0.32,   4.0, 145.0, 0.08,  340.0, 1.5, 0.34, 0.54, OscWave::Triangle, OscWave::Saw,      FilterMode::LowPass,  DriveMode::Soft, 114.0, &P_ARP,    &[48,51,55,60,55,51,48,55, 48,51,55,60,58,55,51,48], [0, -4, -7, -2]),
                mk_preset("West-Coast Fold",     2850.0, 0.42,  10.0, 210.0, 0.46,  300.0, 5.8, 0.34, 0.36, OscWave::Triangle, OscWave::Sine,     FilterMode::LowPass,  DriveMode::Fold, 122.0, &P_ACID,   &[50,50,62,53,50,57,50,60, 50,50,57,55,62,60,57,53], [0, 2, -2, -5]),
                mk_preset("Screaming Rez Lead",  1950.0, 0.86,   5.0, 240.0, 0.58,  260.0, 6.8, 0.22, 0.28, OscWave::Saw,      OscWave::Square,   FilterMode::LowPass,  DriveMode::Hard, 130.0, &P_TECHNO, &[52,55,52,59,64,59,57,55, 52,55,52,60,59,57,55,54], [0, 3, -2, 0]),
                mk_preset("Hollow Bandpass Funk",1350.0, 0.72,  14.0, 260.0, 0.44,  380.0, 2.8, 0.50, 0.44, OscWave::Saw,      OscWave::Square,   FilterMode::BandPass, DriveMode::Tube, 118.0, &P_FUNK,   &[48,48,60,48,48,55,58,48, 48,48,48,53,48,55,51,48], [0, 5, 3, -2]),
                mk_preset("Cyber Shimmer HP",    1800.0, 0.56,  65.0, 340.0, 0.58,  720.0, 4.2, 0.58, 0.68, OscWave::Triangle, OscWave::Saw,      FilterMode::HighPass, DriveMode::Fold, 128.0, &P_ARP,    &[60,63,67,72,67,63,60,67, 58,62,65,70,65,62,58,65], [0, -4, -7, -2]),
                mk_preset("Dreamy Lo-Fi Keys",   1220.0, 0.24,  14.0, 360.0, 0.44,  480.0, 2.0, 0.72, 0.46, OscWave::Triangle, OscWave::Sine,     FilterMode::LowPass,  DriveMode::Soft,  92.0, &P_DUB,    &[53,53,53,57,53,53,60,53, 55,55,55,55,58,55,62,55], [0, -5, -2, -7]),
                mk_preset("Rotary Organ Groove", 3600.0, 0.18,   3.0,  60.0, 1.00,   50.0, 2.4, 0.64, 0.32, OscWave::Square,   OscWave::Sine,     FilterMode::LowPass,  DriveMode::Tube, 120.0, &P_FUNK,   &[48,48,55,48,48,58,60,48, 53,53,53,58,53,60,55,53], [0, 0, 5, 7]),
                mk_preset("Fat Detuned Hoover",  1750.0, 0.48,  28.0, 320.0, 0.80,  440.0, 5.2, 0.68, 0.38, OscWave::Saw,      OscWave::Saw,      FilterMode::LowPass,  DriveMode::Tube, 136.0, &P_TECHNO, &[45,45,45,48,52,45,50,45, 45,45,45,55,52,45,48,45], [0, 0, -2, 3]),
                mk_preset("Glass Marimba",       3200.0, 0.22,   2.0, 110.0, 0.02,  260.0, 1.2, 0.18, 0.40, OscWave::Sine,     OscWave::Triangle, FilterMode::LowPass,  DriveMode::Soft, 110.0, &P_ARP,    &[60,64,67,72,67,64,60,67, 62,65,69,74,69,65,62,69], [0, -3, -7, -5]),
                mk_preset("Ambient Space Swell", 1420.0, 0.30, 850.0, 800.0, 0.82, 1800.0, 1.3, 0.66, 0.78, OscWave::Saw,      OscWave::Triangle, FilterMode::LowPass,  DriveMode::Soft,  78.0, &P_PAD,    &[48,48,48,48,55,55,55,55, 51,51,51,51,58,58,58,58], [0, -4, -7, -2]),
            ],
            current: 0,
        },
        "Presets )))",
        Vec2::new(620.0, 12.0),
    );
    presets.panel_pos = Vec2::new(604.0, 10.0);
    presets.size = Vec2::new(236.0, 80.0);
    let _ = m.add_node(presets);

    // 1. MIDI Keyboard -> 64-Step (4-Bar) Sequencer (merges live keys + acid sequence!)
    let mut kbd = make_node(
        NodeKind::MidiKeyboard {
            octave: 3,
            pc_keys_enabled: true,
            held_notes: Vec::new(),
            last_note: Some(48),
        },
        "MIDI Keyboard",
        Vec2::new(30.0, 74.0),
    );
    kbd.panel_pos = Vec2::new(22.0, 466.0);
    kbd.size = Vec2::new(430.0, 118.0);
    let kbd_id = m.add_node(kbd);

    let (init_act, init_notes) = make_4bar(
        &P_ACID,
        &[48,48,60,51,48,55,48,58, 48,48,55,51,60,58,55,51],
        [0, 0, -4, -2],
    );
    let (w_len, w_act, w_notes, w_acc) = make_seq_buffers(64, &init_act, &init_notes);
    let mut seq = make_node(
        NodeKind::StepSequencer {
            bpm: 124.0,
            playing: false,
            gate_ratio: 0.58,
            step_count: w_len,
            steps_active: w_act,
            steps_note: w_notes,
            steps_accent: w_acc,
            view_page: 0,
            current_step: 0,
            accum_ms: 0.0,
            step_trig_seq: 0,
            held_notes: Vec::new(),
        },
        "64-Step Seq",
        Vec2::new(30.0, 212.0),
    );
    seq.panel_pos = Vec2::new(22.0, 268.0);
    seq.size = Vec2::new(430.0, 186.0);
    let seq_id = m.add_node(seq);

    // 2. Knobs: Cutoff, Resonance, Attack, Decay, Sustain, Release, Drive, Chorus, Reverb, Master Vol
    let mk_knob = |label: &str, val: f64, min: f64, max: f64, unit: &str, pos: Vec2, ppos: Vec2| {
        let mut n = make_node(
            NodeKind::Knob {
                value: val,
                min,
                max,
                unit: unit.into(),
            },
            label,
            pos,
        );
        n.panel_pos = ppos;
        n.size = Vec2::new(82.0, 90.0);
        n
    };

    let cutoff_id = m.add_node(mk_knob("Cutoff", 1050.0, 90.0, 7500.0, "Hz", Vec2::new(30.0, 418.0), Vec2::new(22.0, 58.0)));
    let res_id = m.add_node(mk_knob("Resonance", 0.68, 0.0, 0.93, "Q", Vec2::new(124.0, 418.0), Vec2::new(112.0, 58.0)));
    let atk_id = m.add_node(mk_knob("Attack", 6.0, 2.0, 1200.0, "ms", Vec2::new(218.0, 418.0), Vec2::new(202.0, 58.0)));
    let dec_id = m.add_node(mk_knob("Decay", 160.0, 10.0, 1800.0, "ms", Vec2::new(312.0, 418.0), Vec2::new(292.0, 58.0)));
    let sus_id = m.add_node(mk_knob("Sustain", 0.35, 0.0, 1.0, "", Vec2::new(30.0, 520.0), Vec2::new(382.0, 58.0)));
    let rel_id = m.add_node(mk_knob("Release", 180.0, 15.0, 2400.0, "ms", Vec2::new(124.0, 520.0), Vec2::new(382.0, 162.0)));

    let drv_amt_id = m.add_node(mk_knob("Drive Amt", 3.6, 1.0, 14.0, "x", Vec2::new(218.0, 520.0), Vec2::new(22.0, 162.0)));
    let chor_mix_id = m.add_node(mk_knob("Chorus Mix", 0.20, 0.0, 0.85, "", Vec2::new(312.0, 520.0), Vec2::new(112.0, 162.0)));
    let rev_mix_id = m.add_node(mk_knob("Reverb Mix", 0.22, 0.0, 0.85, "", Vec2::new(406.0, 520.0), Vec2::new(202.0, 162.0)));
    let vol_id = m.add_node(mk_knob("Master Vol", 0.42, 0.0, 1.0, "", Vec2::new(500.0, 520.0), Vec2::new(292.0, 162.0)));

    // 3. Polyphonic Voice Chain (White 8v)
    let osc1_id = m.add_node(make_node(
        NodeKind::PolyOsc {
            waveform: OscWave::Saw,
            semitones: 0.0,
            detune_cents: -6.0,
            gain: 0.45,
        },
        "Poly Osc 1",
        Vec2::new(520.0, 114.0),
    ));
    let osc2_id = m.add_node(make_node(
        NodeKind::PolyOsc {
            waveform: OscWave::Square,
            semitones: -12.0,
            detune_cents: 6.0,
            gain: 0.32,
        },
        "Poly Osc 2",
        Vec2::new(520.0, 232.0),
    ));
    let filt1_id = m.add_node(make_node(
        NodeKind::PolyFilter {
            mode: FilterMode::LowPass,
            cutoff_hz: 1050.0,
            resonance: 0.68,
            env_amt_hz: 2200.0,
        },
        "Poly Filter 1",
        Vec2::new(720.0, 114.0),
    ));
    let filt2_id = m.add_node(make_node(
        NodeKind::PolyFilter {
            mode: FilterMode::LowPass,
            cutoff_hz: 1050.0,
            resonance: 0.68,
            env_amt_hz: 2200.0,
        },
        "Poly Filter 2",
        Vec2::new(720.0, 232.0),
    ));
    let mut adsr1 = make_node(
        NodeKind::PolyAdsr {
            attack_ms: 6.0,
            decay_ms: 160.0,
            sustain: 0.35,
            release_ms: 180.0,
        },
        "ADSR Env",
        Vec2::new(920.0, 96.0),
    );
    adsr1.panel_pos = Vec2::new(472.0, 424.0);
    adsr1.size = Vec2::new(196.0, 118.0);
    let adsr1_id = m.add_node(adsr1);

    let mut adsr2 = make_node(
        NodeKind::PolyAdsr {
            attack_ms: 6.0,
            decay_ms: 160.0,
            sustain: 0.35,
            release_ms: 180.0,
        },
        "ADSR Env 2",
        Vec2::new(920.0, 240.0),
    );
    adsr2.show_on_panel = false;
    let adsr2_id = m.add_node(adsr2);

    let comb_id = m.add_node(make_node(
        NodeKind::PolyCombiner { gain: 0.38 },
        "Poly -> Mono",
        Vec2::new(1150.0, 178.0),
    ));

    // 4. FX Chain (Blue Mono): Drive -> Chorus -> Delay -> Reverb -> Scope -> Spectrum -> Audio Out
    let drv_id = m.add_node(make_node(
        NodeKind::AudioDrive {
            mode: DriveMode::Tube,
            drive: 3.6,
            mix: 0.60,
        },
        "Analog Drive",
        Vec2::new(595.0, 396.0),
    ));
    let chor_id = m.add_node(make_node(
        NodeKind::AudioChorus {
            rate_hz: 0.72,
            depth_ms: 3.4,
            mix: 0.20,
        },
        "BBD Chorus",
        Vec2::new(790.0, 396.0),
    ));
    let rev_id = m.add_node(make_node(
        NodeKind::AudioReverb {
            room_size: 0.76,
            damping: 0.45,
            mix: 0.22,
        },
        "Hall Reverb",
        Vec2::new(972.0, 396.0),
    ));

    let mut scope = make_node(NodeKind::AudioScope, "Oscilloscope", Vec2::new(1155.0, 360.0));
    scope.panel_pos = Vec2::new(478.0, 108.0);
    scope.size = Vec2::new(362.0, 144.0);
    let scope_id = m.add_node(scope);

    let mut spec = make_node(
        NodeKind::AudioSpectrum,
        "FFT Spectrum",
        Vec2::new(1155.0, 524.0),
    );
    spec.panel_pos = Vec2::new(478.0, 268.0);
    spec.size = Vec2::new(362.0, 142.0);
    let spec_id = m.add_node(spec);

    let mut out = make_node(
        NodeKind::AudioOut {
            gain: 0.42,
            muted: false,
        },
        "Audio Out",
        Vec2::new(1558.0, 420.0),
    );
    out.panel_pos = Vec2::new(684.0, 440.0);
    let out_id = m.add_node(out);

    // Wire MIDI: Keyboard -> StepSequencer (merge!) -> Poly Oscs / Filters / ADSRs
    let _ = m.connect(kbd_id, 0, seq_id, 0);
    for t in [osc1_id, osc2_id] {
        let _ = m.connect(seq_id, 0, t, 0);
    }
    for t in [filt1_id, filt2_id] {
        let _ = m.connect(seq_id, 0, t, 3);
        let _ = m.connect(cutoff_id, 0, t, 1);
        let _ = m.connect(res_id, 0, t, 2);
    }
    for t in [adsr1_id, adsr2_id] {
        let _ = m.connect(seq_id, 0, t, 1);
        let _ = m.connect(atk_id, 0, t, 2);
        let _ = m.connect(dec_id, 0, t, 3);
        let _ = m.connect(sus_id, 0, t, 4);
        let _ = m.connect(rel_id, 0, t, 5);
    }

    // Wire White Poly voice paths
    let _ = m.connect(osc1_id, 0, filt1_id, 0);
    let _ = m.connect(osc2_id, 0, filt2_id, 0);
    let _ = m.connect(filt1_id, 0, adsr1_id, 0);
    let _ = m.connect(filt2_id, 0, adsr2_id, 0);
    let _ = m.connect(adsr1_id, 0, comb_id, 0);
    let _ = m.connect(adsr2_id, 0, comb_id, 1);

    // Wire Blue FX Rack -> Scope -> FFT -> Audio Out
    let _ = m.connect(comb_id, 0, drv_id, 0);
    let _ = m.connect(drv_amt_id, 0, drv_id, 1);
    let _ = m.connect(drv_id, 0, chor_id, 0);
    let _ = m.connect(chor_mix_id, 0, chor_id, 3);
    let _ = m.connect(chor_id, 0, rev_id, 0);
    let _ = m.connect(rev_mix_id, 0, rev_id, 3);
    let _ = m.connect(rev_id, 0, scope_id, 0);
    let _ = m.connect(scope_id, 0, spec_id, 0);
    let _ = m.connect(spec_id, 0, out_id, 0);
    let _ = m.connect(vol_id, 0, out_id, 2);

    sc
}
