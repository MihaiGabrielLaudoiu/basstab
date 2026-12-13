//! Sintetizador de bajo para generar fixtures (riffs MIDI -> wav).
//! Módulo standalone: `main.rs` no lo declara; los tests lo incluyen con
//! `#[path = "../src/synth.rs"]`. Sin dependencias más allá de `hound`.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start: f32,
    pub dur: f32,
    pub midi: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Waveform {
    Sine,
    Saw,
}

#[derive(Clone, Copy, Debug)]
pub struct SynthConfig {
    pub sample_rate: u32,
    pub waveform: Waveform,
    pub amplitude: f32,
    pub attack_s: f32,
    pub decay_s: f32,
    pub sustain: f32,
    pub release_s: f32,
    /// Corte del filtro paso-bajo monópolo (Hz); `<=0` desactiva.
    pub lowpass_hz: f32,
}

impl Default for SynthConfig {
    fn default() -> Self {
        Self {
            sample_rate: 44100,
            waveform: Waveform::Saw,
            amplitude: 0.8,
            attack_s: 0.010,
            decay_s: 0.080,
            sustain: 0.7,
            release_s: 0.050,
            lowpass_hz: 1200.0,
        }
    }
}

pub fn midi_to_freq(midi: i32) -> f32 {
    440.0 * 2f32.powf((midi as f32 - 69.0) / 12.0)
}

fn envelope(t: f32, dur: f32, cfg: &SynthConfig) -> f32 {
    let (a, d, r) = (
        cfg.attack_s.max(1e-4),
        cfg.decay_s.max(0.0),
        cfg.release_s.max(0.0),
    );
    if t < a {
        return t / a;
    }
    if t < a + d {
        let k = if d > 0.0 { (t - a) / d } else { 1.0 };
        return 1.0 + (cfg.sustain - 1.0) * k;
    }
    if t > dur - r && r > 0.0 {
        return cfg.sustain * ((dur - t) / r).clamp(0.0, 1.0);
    }
    cfg.sustain
}

/// Renderiza las notas (aditivo, con cola de release) a muestras mono;
/// longitud = fin de la última nota + release.
pub fn render(notes: &[Note], cfg: &SynthConfig) -> Vec<f32> {
    if notes.is_empty() {
        return Vec::new();
    }
    let sr = cfg.sample_rate as f32;
    let end = notes.iter().map(|n| n.start + n.dur).fold(0f32, f32::max) + cfg.release_s;
    let mut out = vec![0f32; (end * sr) as usize];
    let alpha = if cfg.lowpass_hz > 0.0 {
        let rc = 1.0 / (2.0 * std::f32::consts::PI * cfg.lowpass_hz);
        1.0 / (1.0 + rc * sr)
    } else {
        1.0
    };
    for n in notes {
        let freq = midi_to_freq(n.midi);
        let s0 = (n.start * sr) as usize;
        let len = ((n.dur + cfg.release_s) * sr) as usize;
        let (mut lp, mut phase) = (0f32, 0f32);
        for i in 0..len {
            if s0 + i >= out.len() {
                break;
            }
            let t = i as f32 / sr;
            let raw = match cfg.waveform {
                Waveform::Sine => (2.0 * std::f32::consts::PI * freq * t).sin(),
                Waveform::Saw => {
                    let p = (freq * t + phase).fract();
                    2.0 * p - 1.0
                }
            };
            lp += alpha * (raw - lp);
            out[s0 + i] += lp * envelope(t, n.dur, cfg) * cfg.amplitude;
        }
        let _ = &mut phase;
    }
    out.iter_mut().for_each(|s| *s = s.clamp(-1.0, 1.0));
    out
}

pub fn write_wav(
    path: &str,
    samples: &[f32],
    sample_rate: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec)?;
    for &s in samples {
        w.write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)?;
    }
    w.finalize()?;
    Ok(())
}

/// Riff de referencia, transcrito a mano (ver tests/fixtures/another_one.json):
/// 2 compases en Mi menor a 116 BPM, corcheas (0.2586 s). Vacío = silencio.
pub fn riff_another_one() -> Vec<Note> {
    let slot = 60.0 / 116.0 / 2.0;
    // (slot, midi); patrón tipo: E E _ E _ E G A | G _ E E _ D B _ (2ª vez varía)
    let raw: &[(usize, i32)] = &[
        (0, 40),
        (1, 40),
        (3, 40),
        (5, 40),
        (6, 43),
        (7, 45),
        (8, 43),
        (10, 40),
        (11, 40),
        (13, 38),
        (14, 47),
        (16, 40),
        (17, 40),
        (19, 40),
        (21, 40),
        (22, 43),
        (23, 45),
        (24, 43),
        (26, 40),
        (27, 40),
        (29, 38),
        (30, 35),
    ];
    raw.iter()
        .map(|&(s, m)| Note {
            start: s as f32 * slot,
            dur: slot * 0.9,
            midi: m,
        })
        .collect()
}

#[cfg(test)]
mod unit {
    use super::*;
    #[test]
    fn freq_a4() {
        assert!((midi_to_freq(69) - 440.0).abs() < 0.01);
        assert!((midi_to_freq(28) - 41.20).abs() < 0.05);
    }
    #[test]
    fn empty_is_silent() {
        assert!(render(&[], &SynthConfig::default()).is_empty());
    }
}
