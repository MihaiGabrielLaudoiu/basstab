#[path = "../src/synth.rs"]
mod synth;
use synth::*;

/// Extrae enteros tras `"midi":` sin depender de serde.
fn fixture_notes() -> Vec<Note> {
    let txt = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/another_one.json"
    ))
    .unwrap();
    let num = |key: &str, s: &str| {
        s.split(key)
            .nth(1)
            .unwrap()
            .trim_start_matches(|c: char| !c.is_ascii_digit() && c != '-')
            .split([',', '}', '\n'])
            .next()
            .unwrap()
            .trim()
            .parse::<f32>()
            .unwrap()
    };
    txt.lines()
        .filter(|&l| l.contains("\"midi\""))
        .map(|l| Note {
            start: num("\"start\":", l),
            dur: num("\"dur\":", l),
            midi: num("\"midi\":", l) as i32,
        })
        .collect()
}

#[test]
fn fixture_matches_riff() {
    let (a, b) = (fixture_notes(), riff_another_one());
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.midi, y.midi);
        assert!(
            (x.start - y.start).abs() < 0.002 && (x.dur - y.dur).abs() < 0.002,
            "{x:?} vs {y:?}"
        );
    }
    assert!(b.windows(2).all(|w| w[1].start > w[0].start));
}

#[test]
fn render_silence_between_notes_and_peak_bounded() {
    let n = vec![
        Note {
            start: 0.0,
            dur: 0.2,
            midi: 40,
        },
        Note {
            start: 0.5,
            dur: 0.2,
            midi: 43,
        },
    ];
    let cfg = SynthConfig {
        waveform: Waveform::Sine,
        lowpass_hz: 0.0,
        ..Default::default()
    };
    let x = render(&n, &cfg);
    assert!(x.iter().all(|s| s.abs() <= 1.0));
    let gap = &x[(0.32 * 44100.0) as usize..(0.44 * 44100.0) as usize];
    assert!(gap.iter().all(|s| s.abs() < 1e-6), "hueco sin sonido");
}

#[test]
fn sine_period_matches_midi() {
    let cfg = SynthConfig {
        waveform: Waveform::Sine,
        attack_s: 0.001,
        decay_s: 0.0,
        sustain: 1.0,
        release_s: 0.0,
        lowpass_hz: 0.0,
        ..Default::default()
    };
    let x = render(
        &[Note {
            start: 0.0,
            dur: 0.5,
            midi: 69,
        }],
        &cfg,
    );
    let crossings = x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    assert!((crossings as i32 - 220).abs() <= 2, "cruces={crossings}");
}

#[test]
fn saw_has_more_harmonic_content_than_sine() {
    let rms = |x: &[f32]| (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt();
    let base = SynthConfig {
        attack_s: 0.001,
        decay_s: 0.0,
        sustain: 1.0,
        release_s: 0.0,
        lowpass_hz: 0.0,
        ..Default::default()
    };
    let mk = |w| {
        render(
            &[Note {
                start: 0.0,
                dur: 0.5,
                midi: 40,
            }],
            &SynthConfig {
                waveform: w,
                ..base
            },
        )
    };
    // Sierra ideal: RMS=1/sqrt(3)=0.577; seno: 1/sqrt(2)=0.707 (con amp=0.8).
    assert!((rms(&mk(Waveform::Saw)) - 0.8 / 3f32.sqrt()).abs() < 0.03);
    assert!((rms(&mk(Waveform::Sine)) - 0.8 / 2f32.sqrt()).abs() < 0.03);
}

#[test]
fn wav_roundtrip() {
    let cfg = SynthConfig::default();
    let x = render(&riff_another_one(), &cfg);
    let path = std::env::temp_dir().join("basstab_synth_test.wav");
    write_wav(path.to_str().unwrap(), &x, cfg.sample_rate).unwrap();
    let mut r = hound::WavReader::open(&path).unwrap();
    assert_eq!(r.spec().channels, 1);
    assert_eq!(r.spec().sample_rate, 44100);
    let back: Vec<f32> = r
        .samples::<i16>()
        .map(|s| s.unwrap() as f32 / i16::MAX as f32)
        .collect();
    assert_eq!(back.len(), x.len());
    assert!(back.iter().zip(&x).all(|(a, b)| (a - b).abs() < 0.01));
}
