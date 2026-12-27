use std::collections::{HashMap, VecDeque};

use crate::graph::{Module, NodeId, NodeKind, Schematic};
use crate::lua_rt::eval_lua_card;
use crate::types::Value;

/// Always-live deterministic dataflow evaluator.
///
/// Advances timers (`dt_secs`) and propagates values in deterministic
/// topological order across the root module and any nested `SubModule`s.
pub fn evaluate_schematic(schematic: &mut Schematic, dt_secs: f64) {
    let mut wireless: HashMap<String, Value> = HashMap::new();
    evaluate_module(&mut schematic.root, dt_secs, &[], &mut wireless);
}

fn evaluate_module(
    module: &mut Module,
    dt_secs: f64,
    parent_inputs: &[Value],
    wireless: &mut HashMap<String, Value>,
) -> Vec<Value> {
    // 1. Ensure buffers exist and build deterministic topological order.
    for n in &mut module.nodes {
        n.ensure_pin_buffers();
    }

    let order = topo_order(module);

    // Pre-index incoming wires per (to_node, to_pin).
    let mut incoming: HashMap<(NodeId, usize), (NodeId, usize)> = HashMap::new();
    for w in &module.wires {
        incoming.insert((w.to_node, w.to_pin), (w.from_node, w.from_pin));
    }

    // Collect upstream MIDI note lists as MIDI nodes evaluate in topo order
    // so StepSequencer & MidiArp can seamlessly chain with MidiKeyboard!
    let mut midi_notes_by_node: HashMap<NodeId, Vec<u8>> = HashMap::new();

    // Track ModuleIn index order for feeding parent_inputs into child ModuleIn nodes.
    let mut mod_in_indices: HashMap<NodeId, usize> = HashMap::new();
    let mut mod_in_counter = 0usize;
    for n in &module.nodes {
        if matches!(n.kind, NodeKind::ModuleIn { .. }) {
            mod_in_indices.insert(n.id, mod_in_counter);
            mod_in_counter += 1;
        }
    }

    // 2. Evaluate each node in deterministic order.
    for node_id in order {
        // Pull latest values from upstream output pins into this node's input_values.
        let in_len = module
            .node(node_id)
            .map(|n| n.input_values.len())
            .unwrap_or(0);
        let mut pulled: Vec<(usize, Value)> = Vec::new();
        for pin_idx in 0..in_len {
            if let Some(&(src_id, src_pin)) = incoming.get(&(node_id, pin_idx)) {
                if let Some(src_val) = module
                    .node(src_id)
                    .and_then(|src| src.output_values.get(src_pin))
                    .cloned()
                {
                    pulled.push((pin_idx, src_val));
                }
            }
        }

        let Some(node) = module.node_mut(node_id) else {
            continue;
        };
        let mut connected_in = vec![false; in_len];
        for (pin_idx, val) in pulled {
            node.input_values[pin_idx] = val;
            connected_in[pin_idx] = true;
        }

        let inputs = node.input_values.clone();
        match &mut node.kind {
            NodeKind::Knob {
                value, min, max, ..
            } => {
                if connected_in.first().copied().unwrap_or(false) {
                    *value = inputs[0].as_f64().clamp(*min, *max);
                }
                node.output_values[0] = Value::Float(*value);
            }
            NodeKind::Slider { value, min, max } => {
                if connected_in.first().copied().unwrap_or(false) {
                    *value = inputs[0].as_f64().clamp(*min, *max);
                }
                node.output_values[0] = Value::Float(*value);
            }
            NodeKind::Toggle { state } => {
                if connected_in.first().copied().unwrap_or(false) {
                    *state = inputs[0].as_bool();
                }
                node.output_values[0] = Value::Bool(*state);
            }
            NodeKind::Button {
                pulse_count, held, ..
            } => {
                node.output_values[0] = Value::Trigger(*pulse_count);
                node.output_values[1] = Value::Bool(*held);
            }
            NodeKind::Led { .. } | NodeKind::BarMeter { .. } | NodeKind::DisplayWindow { .. } => {}
            NodeKind::EditBox { text } => {
                if connected_in.first().copied().unwrap_or(false) {
                    *text = inputs[0].as_string();
                }
                node.output_values[0] = Value::String(text.clone());
                node.output_values[1] = Value::Float(text.trim().parse::<f64>().unwrap_or(0.0));
            }
            NodeKind::Dropdown { options, selected } => {
                if connected_in.first().copied().unwrap_or(false) && !options.is_empty() {
                    let idx = inputs[0].as_i64().clamp(0, (options.len() - 1) as i64) as usize;
                    *selected = idx;
                }
                let text = options.get(*selected).cloned().unwrap_or_default();
                node.output_values[0] = Value::Int(*selected as i64);
                node.output_values[1] = Value::String(text);
            }
            NodeKind::Label { text, .. } => {
                if connected_in.first().copied().unwrap_or(false) {
                    *text = inputs[0].as_string();
                }
            }

            NodeKind::Add => {
                node.output_values[0] = Value::Float(inputs[0].as_f64() + inputs[1].as_f64());
            }
            NodeKind::Sub => {
                node.output_values[0] = Value::Float(inputs[0].as_f64() - inputs[1].as_f64());
            }
            NodeKind::Mul => {
                node.output_values[0] = Value::Float(inputs[0].as_f64() * inputs[1].as_f64());
            }
            NodeKind::Div => {
                let b = inputs[1].as_f64();
                let res = if b.abs() < 1e-12 {
                    0.0
                } else {
                    inputs[0].as_f64() / b
                };
                node.output_values[0] = Value::Float(res);
            }
            NodeKind::Abs => {
                node.output_values[0] = Value::Float(inputs[0].as_f64().abs());
            }
            NodeKind::Clamp { min, max } => {
                node.output_values[0] = Value::Float(inputs[0].as_f64().clamp(*min, *max));
            }
            NodeKind::MapRange {
                in_min,
                in_max,
                out_min,
                out_max,
            } => {
                let x = inputs[0].as_f64();
                let span = *in_max - *in_min;
                let t = if span.abs() < 1e-12 {
                    0.0
                } else {
                    (x - *in_min) / span
                };
                node.output_values[0] = Value::Float(*out_min + t * (*out_max - *out_min));
            }
            NodeKind::Format { template } => {
                let out = format_template(template, &inputs[0]);
                node.output_values[0] = Value::String(out);
            }

            NodeKind::WatchFloat => {
                node.output_values[0] = Value::Float(inputs[0].as_f64());
            }
            NodeKind::WatchInt => {
                node.output_values[0] = Value::Int(inputs[0].as_i64());
            }
            NodeKind::WatchString => {
                node.output_values[0] = Value::String(inputs[0].as_string());
            }
            NodeKind::WatchBool => {
                node.output_values[0] = Value::Bool(inputs[0].as_bool());
            }
            NodeKind::TriggerCounter { count, last_trig } => {
                let seq = inputs[0].trigger_seq();
                if seq > *last_trig {
                    *count += (seq - *last_trig) as i64;
                    *last_trig = seq;
                }
                if connected_in.get(1).copied().unwrap_or(false) && inputs[1].trigger_seq() > 0 {
                    // Edge reset handled via explicit button or wire seq change
                }
                node.output_values[0] = Value::Int(*count);
            }
            NodeKind::Pulser {
                interval_ms,
                enabled,
                accum_ms,
                pulse_count,
                blink_ms,
            } => {
                if connected_in.first().copied().unwrap_or(false) {
                    *interval_ms = inputs[0].as_f64().clamp(20.0, 60_000.0);
                }
                if connected_in.get(1).copied().unwrap_or(false) {
                    *enabled = inputs[1].as_bool();
                }
                let dt_ms = (dt_secs * 1000.0).clamp(0.0, 250.0);
                if *enabled {
                    *accum_ms += dt_ms;
                    if *accum_ms >= *interval_ms {
                        *accum_ms %= *interval_ms;
                        *pulse_count += 1;
                        *blink_ms = 90.0;
                    }
                }
                if *blink_ms > 0.0 {
                    *blink_ms = (*blink_ms - dt_ms).max(0.0);
                }
                node.output_values[0] = Value::Trigger(*pulse_count);
                node.output_values[1] = Value::Bool(*blink_ms > 0.0);
            }
            NodeKind::Selector => {
                let idx = inputs[0].as_i64().clamp(0, 2) as usize;
                node.output_values[0] = inputs[1 + idx].clone();
            }
            NodeKind::WirelessSend { channel } => {
                if !channel.is_empty() && connected_in.first().copied().unwrap_or(false) {
                    wireless.insert(channel.clone(), inputs[0].clone());
                }
            }
            NodeKind::WirelessRecv { channel } => {
                if let Some(v) = wireless.get(channel) {
                    node.output_values[0] = v.clone();
                }
            }
            NodeKind::LuaCard {
                code,
                enabled,
                out_count,
                has_view,
                last_error,
                watches,
                ..
            } => {
                if *enabled {
                    let res = eval_lua_card(code, &inputs, *out_count, *has_view);
                    *last_error = res.error;
                    *watches = res.watches;
                    let mut pin_cursor = 0usize;
                    if *has_view {
                        if let Some(cmds) = res.view {
                            node.output_values[pin_cursor] = Value::View(cmds);
                        }
                        pin_cursor += 1;
                    }
                    for v in res.outputs {
                        if pin_cursor < node.output_values.len() {
                            node.output_values[pin_cursor] = v;
                            pin_cursor += 1;
                        }
                    }
                }
            }
            NodeKind::SubModule { module: child } => {
                let child_outs = evaluate_module(child, dt_secs, &inputs, wireless);
                for (i, v) in child_outs.into_iter().enumerate() {
                    if i < node.output_values.len() {
                        node.output_values[i] = v;
                    }
                }
            }
            NodeKind::ModuleIn { .. } => {
                if let Some(&idx) = mod_in_indices.get(&node_id) {
                    if let Some(v) = parent_inputs.get(idx) {
                        node.output_values[0] = v.clone();
                    }
                }
            }
            NodeKind::ModuleOut { .. } => {}

            // Audio nodes pull their Green control parameters so the real-time
            // audio engine snapshot always reflects live Knobs/LFOs/Sliders.
            NodeKind::AudioOsc { freq, gain, .. } => {
                if connected_in.first().copied().unwrap_or(false) {
                    *freq = inputs[0].as_f64().clamp(10.0, 18_000.0);
                }
                if connected_in.get(1).copied().unwrap_or(false) {
                    *gain = inputs[1].as_f64().clamp(0.0, 2.0);
                }
            }
            NodeKind::AudioLfo {
                waveform,
                rate_hz,
                depth,
                offset,
                phase,
            } => {
                if connected_in.first().copied().unwrap_or(false) {
                    *rate_hz = inputs[0].as_f64().clamp(0.02, 40.0);
                }
                if connected_in.get(1).copied().unwrap_or(false) {
                    *depth = inputs[1].as_f64();
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *offset = inputs[2].as_f64();
                }
                *phase = (*phase + *rate_hz * dt_secs).fract();
                let w = match waveform {
                    crate::audio::OscWave::Sine => (*phase * std::f64::consts::TAU).sin(),
                    crate::audio::OscWave::Saw => 2.0 * *phase - 1.0,
                    crate::audio::OscWave::Square => {
                        if *phase < 0.5 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    crate::audio::OscWave::Triangle => 1.0 - 4.0 * (*phase - 0.5).abs(),
                };
                node.output_values[0] = Value::Float(*offset + w * *depth);
            }
            NodeKind::AudioFilter {
                cutoff_hz,
                resonance,
                ..
            } => {
                if connected_in.get(1).copied().unwrap_or(false) {
                    *cutoff_hz = inputs[1].as_f64().clamp(30.0, 16_000.0);
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *resonance = inputs[2].as_f64().clamp(0.0, 0.96);
                }
            }
            NodeKind::AudioGain { gain } => {
                if connected_in.get(1).copied().unwrap_or(false) {
                    *gain = inputs[1].as_f64().clamp(0.0, 2.0);
                }
            }
            NodeKind::AudioMixer | NodeKind::AudioScope | NodeKind::AudioSpectrum => {}
            NodeKind::AudioIn { gain, .. } => {
                if connected_in.first().copied().unwrap_or(false) {
                    *gain = inputs[0].as_f64().clamp(0.0, 4.0);
                }
            }
            NodeKind::AudioDelay {
                delay_ms,
                feedback,
                mix,
            } => {
                if connected_in.get(1).copied().unwrap_or(false) {
                    *delay_ms = inputs[1].as_f64().clamp(5.0, 1500.0);
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *feedback = inputs[2].as_f64().clamp(0.0, 0.94);
                }
                if connected_in.get(3).copied().unwrap_or(false) {
                    *mix = inputs[3].as_f64().clamp(0.0, 1.0);
                }
            }
            NodeKind::AudioOut { gain, .. } => {
                if connected_in.get(2).copied().unwrap_or(false) {
                    *gain = inputs[2].as_f64().clamp(0.0, 1.5);
                }
            }
            NodeKind::MidiKeyboard {
                held_notes,
                last_note,
                ..
            } => {
                midi_notes_by_node.insert(node_id, held_notes.clone());
                node.output_values[0] = Value::Int(held_notes.len() as i64);
                node.output_values[1] = Value::Bool(!held_notes.is_empty());
                node.output_values[2] = Value::Int(last_note.unwrap_or(60) as i64);
            }
            NodeKind::StepSequencer {
                bpm,
                playing,
                gate_ratio,
                step_count,
                steps_active,
                steps_note,
                current_step,
                accum_ms,
                step_trig_seq,
                held_notes,
                ..
            } => {
                if connected_in.get(1).copied().unwrap_or(false) {
                    *bpm = inputs[1].as_f64().clamp(30.0, 260.0);
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *playing = inputs[2].as_bool();
                }
                let mut merged = incoming
                    .get(&(node_id, 0))
                    .and_then(|(src, _)| midi_notes_by_node.get(src))
                    .cloned()
                    .unwrap_or_default();

                let len = (*step_count).clamp(1, steps_active.len().min(steps_note.len()).max(1));
                if *current_step >= len {
                    *current_step = 0;
                }
                let step_ms = 60_000.0 / (*bpm * 4.0); // 16th notes
                let dt_ms = (dt_secs * 1000.0).clamp(0.0, 200.0);
                if *playing {
                    *accum_ms += dt_ms;
                    if *accum_ms >= step_ms {
                        *accum_ms %= step_ms;
                        *current_step = (*current_step + 1) % len;
                        if steps_active.get(*current_step).copied().unwrap_or(false) {
                            *step_trig_seq += 1;
                        }
                    }
                    let in_gate = *accum_ms < step_ms * (*gate_ratio).clamp(0.1, 0.95);
                    if in_gate && steps_active.get(*current_step).copied().unwrap_or(false) {
                        let note = steps_note.get(*current_step).copied().unwrap_or(48);
                        if !merged.contains(&note) {
                            merged.push(note);
                        }
                    }
                }
                *held_notes = merged.clone();
                midi_notes_by_node.insert(node_id, merged);
                node.output_values[0] = Value::Int(held_notes.len() as i64);
                node.output_values[1] = Value::Int(*current_step as i64);
                node.output_values[2] = Value::Trigger(*step_trig_seq);
            }
            NodeKind::MidiArp {
                mode,
                bpm,
                rate_div,
                octaves,
                enabled,
                accum_ms,
                step_idx,
                held_notes,
            } => {
                if connected_in.get(1).copied().unwrap_or(false) {
                    *bpm = inputs[1].as_f64().clamp(30.0, 260.0);
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *enabled = inputs[2].as_bool();
                }
                let mut src_notes = incoming
                    .get(&(node_id, 0))
                    .and_then(|(src, _)| midi_notes_by_node.get(src))
                    .cloned()
                    .unwrap_or_default();
                src_notes.sort_unstable();
                src_notes.dedup();

                if !*enabled || src_notes.is_empty() {
                    *held_notes = src_notes.clone();
                } else {
                    let mut pool = Vec::new();
                    let octs = (*octaves).clamp(1, 3);
                    for o in 0..octs {
                        for &n in &src_notes {
                            let v = n.saturating_add((o * 12) as u8).min(108);
                            pool.push(v);
                        }
                    }
                    let step_ms = 60_000.0 / (*bpm * (*rate_div).max(1) as f64);
                    let dt_ms = (dt_secs * 1000.0).clamp(0.0, 200.0);
                    *accum_ms += dt_ms;
                    if *accum_ms >= step_ms {
                        *accum_ms %= step_ms;
                        *step_idx = step_idx.wrapping_add(1);
                    }
                    let len = pool.len();
                    let pick = match mode {
                        crate::graph::ArpMode::Up => pool[*step_idx % len],
                        crate::graph::ArpMode::Down => pool[(len - 1) - (*step_idx % len)],
                        crate::graph::ArpMode::UpDown => {
                            if len <= 1 {
                                pool[0]
                            } else {
                                let period = (len - 1) * 2;
                                let p = *step_idx % period;
                                let idx = if p < len { p } else { period - p };
                                pool[idx]
                            }
                        }
                        crate::graph::ArpMode::Random => {
                            let h = (*step_idx as u64).wrapping_mul(6364136223846793005).wrapping_add(1);
                            pool[(h as usize) % len]
                        }
                    };
                    if *accum_ms < step_ms * 0.72 {
                        *held_notes = vec![pick];
                    } else {
                        held_notes.clear();
                    }
                }
                midi_notes_by_node.insert(node_id, held_notes.clone());
                node.output_values[0] = Value::Int(held_notes.len() as i64);
            }
            NodeKind::AudioDrive { drive, mix, .. } => {
                if connected_in.get(1).copied().unwrap_or(false) {
                    *drive = inputs[1].as_f64().clamp(1.0, 24.0);
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *mix = inputs[2].as_f64().clamp(0.0, 1.0);
                }
            }
            NodeKind::AudioChorus {
                rate_hz,
                depth_ms,
                mix,
            } => {
                if connected_in.get(1).copied().unwrap_or(false) {
                    *rate_hz = inputs[1].as_f64().clamp(0.05, 8.0);
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *depth_ms = inputs[2].as_f64().clamp(0.3, 18.0);
                }
                if connected_in.get(3).copied().unwrap_or(false) {
                    *mix = inputs[3].as_f64().clamp(0.0, 1.0);
                }
            }
            NodeKind::AudioReverb {
                room_size,
                damping,
                mix,
            } => {
                if connected_in.get(1).copied().unwrap_or(false) {
                    *room_size = inputs[1].as_f64().clamp(0.1, 0.96);
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *damping = inputs[2].as_f64().clamp(0.0, 0.95);
                }
                if connected_in.get(3).copied().unwrap_or(false) {
                    *mix = inputs[3].as_f64().clamp(0.0, 1.0);
                }
            }
            NodeKind::DspCodeCard {
                code,
                enabled,
                last_error,
            } => {
                if *enabled {
                    match crate::dsp_code::compile_dsp_code(code) {
                        Ok(_) => *last_error = None,
                        Err(e) => *last_error = Some(e),
                    }
                }
            }
            NodeKind::PresetManager { current, .. } => {
                node.output_values[0] = Value::Int(*current as i64);
            }
            NodeKind::PolyOsc {
                semitones,
                detune_cents,
                gain,
                ..
            } => {
                if connected_in.get(1).copied().unwrap_or(false) {
                    *semitones = inputs[1].as_f64().clamp(-36.0, 36.0);
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *detune_cents = inputs[2].as_f64().clamp(-100.0, 100.0);
                }
                if connected_in.get(3).copied().unwrap_or(false) {
                    *gain = inputs[3].as_f64().clamp(0.0, 2.0);
                }
            }
            NodeKind::PolyFilter {
                cutoff_hz,
                resonance,
                ..
            } => {
                if connected_in.get(1).copied().unwrap_or(false) {
                    *cutoff_hz = inputs[1].as_f64().clamp(30.0, 16_000.0);
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *resonance = inputs[2].as_f64().clamp(0.0, 0.95);
                }
            }
            NodeKind::PolyAdsr {
                attack_ms,
                decay_ms,
                sustain,
                release_ms,
            } => {
                if connected_in.get(2).copied().unwrap_or(false) {
                    *attack_ms = inputs[2].as_f64().clamp(1.0, 4000.0);
                }
                if connected_in.get(3).copied().unwrap_or(false) {
                    *decay_ms = inputs[3].as_f64().clamp(5.0, 5000.0);
                }
                if connected_in.get(4).copied().unwrap_or(false) {
                    *sustain = inputs[4].as_f64().clamp(0.0, 1.0);
                }
                if connected_in.get(5).copied().unwrap_or(false) {
                    *release_ms = inputs[5].as_f64().clamp(5.0, 6000.0);
                }
            }
            NodeKind::PolyCombiner { .. } => {}

            // ── Hardware & Network I/O (parameter overrides from wired Green pins) ──
            NodeKind::SerialPort {
                port_name,
                baud_rate,
                open,
                hex_mode,
                ..
            } => {
                if connected_in.first().copied().unwrap_or(false) {
                    let s = inputs[0].as_string();
                    if !s.trim().is_empty() {
                        *port_name = s.trim().to_string();
                    }
                }
                if connected_in.get(1).copied().unwrap_or(false) {
                    let b = inputs[1].as_i64();
                    if b >= 300 {
                        *baud_rate = b as u32;
                    }
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *open = inputs[2].as_bool();
                }
                if connected_in.get(5).copied().unwrap_or(false) {
                    *hex_mode = inputs[5].as_bool();
                }
            }
            NodeKind::TcpClient {
                host,
                port,
                open,
                hex_mode,
                ..
            } => {
                if connected_in.first().copied().unwrap_or(false) {
                    let s = inputs[0].as_string();
                    if !s.trim().is_empty() {
                        *host = s.trim().to_string();
                    }
                }
                if connected_in.get(1).copied().unwrap_or(false) {
                    let p = inputs[1].as_i64();
                    if (1..=65535).contains(&p) {
                        *port = p as u16;
                    }
                }
                if connected_in.get(2).copied().unwrap_or(false) {
                    *open = inputs[2].as_bool();
                }
                if connected_in.get(5).copied().unwrap_or(false) {
                    *hex_mode = inputs[5].as_bool();
                }
            }
            NodeKind::TcpServer {
                port,
                listening,
                hex_mode,
                ..
            } => {
                if connected_in.first().copied().unwrap_or(false) {
                    let p = inputs[0].as_i64();
                    if (1..=65535).contains(&p) {
                        *port = p as u16;
                    }
                }
                if connected_in.get(1).copied().unwrap_or(false) {
                    *listening = inputs[1].as_bool();
                }
                if connected_in.get(4).copied().unwrap_or(false) {
                    *hex_mode = inputs[4].as_bool();
                }
            }
            NodeKind::HexLog {
                max_lines,
                lines,
                last_trig,
                last_clear_trig,
                last_line_seen,
            } => {
                let clear_seq = inputs.get(2).map(|v| v.trigger_seq()).unwrap_or(0);
                if clear_seq > *last_clear_trig {
                    *last_clear_trig = clear_seq;
                    lines.clear();
                }
                let txt = inputs.first().map(|v| v.as_string()).unwrap_or_default();
                let trig_connected = connected_in.get(1).copied().unwrap_or(false);
                let trig_seq = inputs.get(1).map(|v| v.trigger_seq()).unwrap_or(0);
                let should_append = if trig_connected {
                    if trig_seq > *last_trig {
                        *last_trig = trig_seq;
                        !txt.is_empty()
                    } else {
                        false
                    }
                } else {
                    !txt.is_empty() && txt != *last_line_seen
                };
                if should_append {
                    *last_line_seen = txt.clone();
                    lines.push(txt);
                    let cap = (*max_lines).max(10);
                    if lines.len() > cap {
                        let excess = lines.len() - cap;
                        lines.drain(0..excess);
                    }
                }
                node.output_values[0] = Value::Int(lines.len() as i64);
            }
            NodeKind::ControlForgeTag { host, tag, .. } => {
                if connected_in.first().copied().unwrap_or(false) {
                    let s = inputs[0].as_string();
                    if !s.trim().is_empty() {
                        *host = s.trim().to_string();
                    }
                }
                if connected_in.get(1).copied().unwrap_or(false) {
                    let s = inputs[1].as_string();
                    if !s.trim().is_empty() {
                        *tag = s.trim().to_string();
                    }
                }
            }
        }
    }

    // Collect ModuleOut values in node list order for the parent SubModule.
    module
        .nodes
        .iter()
        .filter_map(|n| match &n.kind {
            NodeKind::ModuleOut { .. } => n.input_values.first().cloned(),
            _ => None,
        })
        .collect()
}

fn format_template(template: &str, val: &Value) -> String {
    if let Some(pos) = template.find("{:.1}") {
        return format!(
            "{}{:.1}{}",
            &template[..pos],
            val.as_f64(),
            &template[pos + 5..]
        );
    }
    if let Some(pos) = template.find("{:.2}") {
        return format!(
            "{}{:.2}{}",
            &template[..pos],
            val.as_f64(),
            &template[pos + 5..]
        );
    }
    if let Some(pos) = template.find("{:04X}") {
        return format!(
            "{}{:04X}{}",
            &template[..pos],
            val.as_i64() & 0xFFFF,
            &template[pos + 6..]
        );
    }
    if let Some(pos) = template.find("{}") {
        return format!(
            "{}{}{}",
            &template[..pos],
            val.as_string(),
            &template[pos + 2..]
        );
    }
    template.to_string()
}

/// Deterministic Kahn topological sort (ties broken by node ID).
/// If a cycle exists, remaining nodes still execute in deterministic node-ID order.
fn topo_order(module: &Module) -> Vec<NodeId> {
    let mut indeg: HashMap<NodeId, usize> = HashMap::new();
    let mut adj: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
    let mut ids: Vec<NodeId> = module.nodes.iter().map(|n| n.id).collect();
    ids.sort_unstable();

    for &id in &ids {
        indeg.insert(id, 0);
        adj.insert(id, Vec::new());
    }
    for w in &module.wires {
        if let (Some(list), Some(d)) = (adj.get_mut(&w.from_node), indeg.get_mut(&w.to_node)) {
            list.push(w.to_node);
            *d += 1;
        }
    }

    let mut q: VecDeque<NodeId> = ids
        .iter()
        .copied()
        .filter(|id| indeg[id] == 0)
        .collect();
    let mut out = Vec::with_capacity(ids.len());

    while let Some(u) = q.pop_front() {
        out.push(u);
        if let Some(neighbors) = adj.get(&u) {
            for &v in neighbors {
                if let Some(d) = indeg.get_mut(&v) {
                    *d = d.saturating_sub(1);
                    if *d == 0 {
                        q.push_back(v);
                    }
                }
            }
        }
    }

    if out.len() < ids.len() {
        for id in ids {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::starter_inclinometer_demo;

    #[test]
    fn starter_demo_evaluates_live_with_zero_lua_errors() {
        let mut sc = starter_inclinometer_demo();
        evaluate_schematic(&mut sc, 0.30);
        evaluate_schematic(&mut sc, 0.30);

        // Verify Lua Card ran cleanly and emitted vector DrawCmds.
        let mut saw_view = false;
        for n in &sc.root.nodes {
            if let NodeKind::LuaCard { last_error, .. } = &n.kind {
                assert!(last_error.is_none(), "Lua error: {:?}", last_error);
                if let Some(Value::View(cmds)) = n.output_values.first() {
                    assert!(cmds.len() >= 4, "Expected vector gauge commands");
                    saw_view = true;
                }
            }
        }
        assert!(saw_view, "Starter demo should evaluate Lua View output");
    }

    #[test]
    fn json_roundtrip_preserves_schematic() {
        let sc = starter_inclinometer_demo();
        let json = sc.to_json_pretty().unwrap();
        let loaded = Schematic::from_json(&json).unwrap();
        assert_eq!(sc.root.nodes.len(), loaded.root.nodes.len());
        assert_eq!(sc.root.wires.len(), loaded.root.wires.len());
    }

    #[test]
    fn standalone_bundle_roundtrip() {
        use crate::graph::{export_standalone_bundle, read_embedded_bundle};
        let dir = std::env::temp_dir();
        let fake_runner = dir.join("ff_test_runner_stub.bin");
        let out_bin = dir.join("ff_test_exported.bin");
        std::fs::write(&fake_runner, b"FAKE_ELF_HEADER_BYTES_1234567890").unwrap();

        let sc = starter_inclinometer_demo();
        export_standalone_bundle(&sc, &fake_runner, &out_bin).unwrap();
        let extracted = read_embedded_bundle(&out_bin).unwrap().expect("embedded bundle present");
        assert_eq!(extracted.title, sc.title);
        assert_eq!(extracted.root.nodes.len(), sc.root.nodes.len());

        let _ = std::fs::remove_file(&fake_runner);
        let _ = std::fs::remove_file(&out_bin);
    }
}
