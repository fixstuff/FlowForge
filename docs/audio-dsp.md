---
id: audio-dsp
title: Audio & Polyphonic DSP
sidebar_position: 2
---

# Audio & Polyphonic DSP Engine

The real-time audio engine runs on `cpal` at the native OS device sample rate (typically 48 kHz) with automatic headless/offline fallback.

## Polyphonic Signal Chain (White Pins)

1. **`MidiKeyboard` / `StepSequencer` / `MidiArp`** produces live MIDI notes (Red pin).
2. **`PolyOsc`** (`Sine`, `Saw`, `Square`, `Tri`) generates up to 8 simultaneous voices with independent semitone transpose and cent detune.
3. **`PolyFilter`** applies a zero-delay-feedback Cytomic State-Variable Filter (`LP`, `BP`, `HP`) per voice with envelope modulation.
4. **`PolyAdsr`** shapes each voice with independent Attack, Decay, Sustain, and Release stages.
5. **`PolyCombiner`** sums all 8 voices into a Blue mono stream for master effects.

## Master Effects & Analysis (Blue Pins)

- **`AudioDrive`:** Soft tanh, asymmetric even-harmonic Tube, Hard clip, and West-Coast Wavefolder (`Fold`).
- **`AudioChorus`:** LFO-modulated fractional-delay stereo-feel chorus.
- **`AudioDelay`:** Tape/echo delay with feedback and dry/wet mix.
- **`AudioReverb`:** Schroeder 4-comb + 2-allpass reverberator with room size and high-frequency damping.
- **`AudioScope` & `AudioSpectrum`:** Rising-edge triggered oscilloscope and 512-point Hann-windowed Radix-2 FFT spectrum analyzer (48 log-spaced bins).
- **`PresetManager`:** Wireless parameter snapshot/recall across every Knob, Slider, Toggle, Oscillator, Filter, and Drive node in the module.
