//! Tests del módulo pitch.
//!
//! Se incluyen `pitch.rs` y `synth.rs` con `#[path]`.

#[path = "../src/pitch.rs"]
mod pitch;
#[path = "../src/synth.rs"]
mod synth;

use pitch::{bandpass, detect_notes, yin_adaptive};
use synth::{render, Note as SynthNote, SynthConfig, Waveform};

fn sr() -> f32 {
    44100.0
}

fn sine_cfg() -> SynthConfig {
    SynthConfig {
        waveform: Waveform::Sine,
        attack_s: 0.001,
        decay_s: 0.0,
        sustain: 1.0,
        release_s: 0.0,
        lowpass_hz: 0.0,
        ..Default::default()
    }
}

fn synth_tone(midi: i32, start: f32, dur: f32) -> Vec<f32> {
    let notes = [SynthNote { start, dur, midi }];
    render(&notes, &sine_cfg())
}

fn noise_frame(n: usize) -> Vec<f32> {
    let mut x: u32 = 12345;
    (0..n)
        .map(|_| {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            ((x >> 8) % 2000) as f32 / 1000.0 - 1.0
        })
        .collect()
}

#[test]
fn yin_frame_de_senial() {
    let x = synth_tone(45, 0.0, 0.5);
    let off = (0.2 * sr()) as usize;
    let frame = &x[off..off + 4096];
    let (f, c) = yin_adaptive(frame, sr()).expect("senal senal");
    assert!((f - 110.0).abs() < 5.0, "f={f}");
    assert!(c > 0.5, "claridad={c}");
}

#[test]
fn yin_frame_de_ruido() {
    let frame = noise_frame(4096);
    assert!(yin_adaptive(&frame, sr()).is_none());
}

#[test]
fn bandpass_quita_dc() {
    let x = vec![0.5f32; 4410];
    let y = bandpass(&x, sr());
    let tail = &y[1000..];
    assert!(tail.iter().all(|v| v.abs() < 1e-2));
}

#[test]
fn bandpass_attenua_por_encima_de_400() {
    let n = 4410;
    let x: Vec<f32> = (0..n)
        .map(|i| (2.0 * std::f32::consts::PI * 1000.0 * (i as f32) / sr()).sin())
        .collect();
    let y = bandpass(&x, sr());
    let rms = |v: &[f32]| (v.iter().map(|s| s * s).sum::<f32>() / v.len() as f32).sqrt();
    assert!(rms(&y) < 0.5 * rms(&x));
}

#[test]
fn detect_una_senial() {
    let x = synth_tone(45, 0.1, 0.5);
    let notes = detect_notes(&x, sr());
    assert_eq!(notes.len(), 1, "notas={notes:?}");
    assert_eq!(notes[0].midi, 45);
    assert!(
        (notes[0].start - 0.1).abs() < 0.05,
        "start={}",
        notes[0].start
    );
    assert!((notes[0].dur - 0.5).abs() < 0.1, "dur={}", notes[0].dur);
}

#[test]
fn detect_dos_notas() {
    let mut x = synth_tone(45, 0.0, 0.3);
    x.extend(synth_tone(48, 0.6, 0.3));
    let notes = detect_notes(&x, sr());
    assert_eq!(notes.len(), 2, "notas={notes:?}");
    assert_eq!(notes[0].midi, 45);
    assert_eq!(notes[1].midi, 48);
}

#[test]
fn detect_saw_sinicial() {
    let notes = [SynthNote {
        start: 0.0,
        dur: 0.5,
        midi: 45,
    }];
    let cfg = SynthConfig {
        waveform: Waveform::Saw,
        ..sine_cfg()
    };
    let x = render(&notes, &cfg);
    let detected = detect_notes(&x, sr());
    assert_eq!(detected.len(), 1, "notas={detected:?}");
    assert_eq!(detected[0].midi, 45);
}

#[test]
fn synth_riff_y_wav_roundtrip() {
    let r = synth::riff_another_one();
    assert!(!r.is_empty());
    let x = synth_tone(45, 0.0, 0.2);
    let path = std::env::temp_dir().join("basstab_pitch_test.wav");
    synth::write_wav(path.to_str().unwrap(), &x, 44100).unwrap();
}

#[test]
fn silencio_sin_notas() {
    let x = vec![0.0f32; 44100];
    assert!(detect_notes(&x, sr()).is_empty());
}

fn detuned_tone(midi: i32, cents: f32, start: f32, dur: f32) -> Vec<f32> {
    let f = synth::midi_to_freq(midi) * 2f32.powf(cents / 1200.0);
    let n = ((start + dur) * sr()) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / sr();
            if t < start {
                0.0
            } else {
                (2.0 * std::f32::consts::PI * f * t).sin() * 0.8
            }
        })
        .collect()
}

fn corrected_midies(x: &[f32]) -> (f32, Vec<i32>) {
    let mut notes = detect_notes(x, sr());
    let freqs: Vec<f32> = notes.iter().map(|n| n.freq).collect();
    let cents = pitch::estimate_tuning_cents(&freqs);
    pitch::retune(&mut notes, cents);
    (cents, notes.iter().map(|n| n.midi).collect())
}

#[test]
fn afinacion_menos_30_cents_misma_nota() {
    let (cents, midis) = corrected_midies(&detuned_tone(45, -30.0, 0.0, 0.5));
    assert!((cents + 30.0).abs() < 15.0, "cents={cents}");
    assert_eq!(midis, vec![45]);
}

#[test]
fn afinacion_mas_40_cents_misma_nota() {
    let (cents, midis) = corrected_midies(&detuned_tone(45, 40.0, 0.0, 0.5));
    assert!((cents - 40.0).abs() < 15.0, "cents={cents}");
    assert_eq!(midis, vec![45]);
}

#[test]
fn estimacion_afinacion_vacia_y_limite() {
    assert_eq!(pitch::estimate_tuning_cents(&[]), 0.0);
    // 49 cents no supera el límite; la mediana manda.
    let f = synth::midi_to_freq(45) * 2f32.powf(49.0 / 1200.0);
    assert!((pitch::estimate_tuning_cents(&[f]) - 49.0).abs() < 0.5);
}

#[test]
fn riff_afinado_sin_cambios() {
    let expected: Vec<synth::Note> = synth::riff_another_one();
    let x = render(&expected, &sine_cfg());
    let mut notes = detect_notes(&x, sr());
    let before: Vec<i32> = notes.iter().map(|n| n.midi).collect();
    let freqs: Vec<f32> = notes.iter().map(|n| n.freq).collect();
    let cents = pitch::estimate_tuning_cents(&freqs);
    assert!(cents.abs() < 20.0, "cents={cents}");
    pitch::retune(&mut notes, cents);
    let after: Vec<i32> = notes.iter().map(|n| n.midi).collect();
    assert_eq!(before, after);
    assert!(!after.is_empty());
}

#[test]
fn nota_corta_se_descarta() {
    let x = synth_tone(45, 0.0, 0.05);
    assert!(detect_notes(&x, sr()).is_empty());
}
