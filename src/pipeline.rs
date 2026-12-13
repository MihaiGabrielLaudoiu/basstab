//! Pipeline end-to-end: wav -> pitch -> rhythm -> fretting -> difficulty -> Tab.

use std::path::Path;

use crate::{alphatex, difficulty, export, musicxml, pitch, rhythm};
pub use crate::{eval, fretting, synth};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Easy,
    Normal,
    Hard,
}

impl Level {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "easy" => Some(Self::Easy),
            "normal" => Some(Self::Normal),
            "hard" => Some(Self::Hard),
            _ => None,
        }
    }

    fn to_difficulty(self) -> difficulty::Level {
        match self {
            Self::Easy => difficulty::Level::Easy,
            Self::Normal => difficulty::Level::Normal,
            Self::Hard => difficulty::Level::Hard,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Opts {
    pub level: Level,
    pub tuning: fretting::Tuning,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            level: Level::Normal,
            tuning: fretting::Tuning::eadg(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabNote {
    pub start: f32,
    pub dur: f32,
    pub midi: i32,
    pub string: usize,
    pub fret: i32,
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub notes: Vec<TabNote>,
    pub bpm: f32,
    #[allow(dead_code)]
    pub tuning: fretting::Tuning,
}

fn read_mono(path: &str) -> Result<(Vec<f32>, f32), String> {
    let mut r = hound::WavReader::open(path).map_err(|e| format!("wav: {e}"))?;
    let spec = r.spec();
    let ch = spec.channels as usize;
    if ch == 0 {
        return Err("wav sin canales".into());
    }
    let max = (1i64 << (spec.bits_per_sample.saturating_sub(1))) as f32;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r
            .samples::<f32>()
            .map(|s| s.map_err(|e| format!("wav: {e}")))
            .collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => r
            .samples::<i32>()
            .map(|s| s.map(|v| v as f32 / max).map_err(|e| format!("wav: {e}")))
            .collect::<Result<_, _>>()?,
    };
    let mono: Vec<f32> = raw
        .chunks(ch)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    let sr = spec.sample_rate as f32;
    Ok((mono, sr))
}

fn decimate(x: &[f32], factor: usize) -> Vec<f32> {
    if factor <= 1 {
        return x.to_vec();
    }
    x.chunks(factor)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect()
}

/// Ejecuta el pipeline completo sobre un wav de bajo.
pub fn run(bass_wav: &str, opts: Opts) -> Result<Tab, String> {
    let (mono, sr) = read_mono(bass_wav)?;
    run_from_samples(&mono, sr, opts)
}

pub fn run_from_samples(mono: &[f32], sr: f32, opts: Opts) -> Result<Tab, String> {
    // Decimate gently for speed; keep enough resolution for pitch detection.
    let factor = ((sr / 22050.0).round() as usize).max(1);
    let x = decimate(mono, factor);
    let sr_d = sr / factor as f32;

    let mut detected = pitch::detect_notes(&x, sr_d);
    // Corrección de afinación global antes de fijar el MIDI.
    let freqs: Vec<f32> = detected.iter().map(|n| n.freq).collect();
    pitch::retune(&mut detected, pitch::estimate_tuning_cents(&freqs));
    if detected.is_empty() {
        return Ok(Tab {
            notes: Vec::new(),
            bpm: 120.0,
            tuning: opts.tuning,
        });
    }

    // Rhythm: quantize/clean. Fall back to 120 BPM if estimation fails.
    let rhythm_notes: Vec<rhythm::Note> = detected
        .iter()
        .map(|n| rhythm::Note {
            start: n.start,
            dur: n.dur,
            midi: n.midi,
        })
        .collect();
    let (cleaned, bpm) = rhythm::clean_and_quantize(rhythm_notes.clone()).unwrap_or_else(|| {
        let mut ns = rhythm_notes;
        rhythm::quantize(&mut ns, 120.0);
        (ns, 120.0)
    });

    // Difficulty: convert to Detected with default confidence (pitch already filtered).
    let dets: Vec<difficulty::Detected> = cleaned
        .iter()
        .map(|n| difficulty::Detected {
            note: difficulty::Note {
                start: n.start,
                dur: n.dur,
                midi: n.midi,
            },
            conf: 1.0,
        })
        .collect();
    let simplified = difficulty::simplify(&dets, opts.level.to_difficulty());

    // Fretting.
    let fret_notes: Vec<fretting::Note> = simplified
        .notes
        .iter()
        .map(|n| fretting::Note {
            start: n.start,
            dur: n.dur,
            midi: n.midi,
        })
        .collect();
    let config = fretting::Config::with_tuning(opts.tuning.clone());
    let positions = config.assign(&fret_notes);

    let notes: Vec<TabNote> = simplified
        .notes
        .iter()
        .zip(positions.iter())
        .map(|(n, p)| TabNote {
            start: n.start,
            dur: n.dur,
            midi: n.midi,
            string: p.string,
            fret: p.fret,
        })
        .collect();

    Ok(Tab {
        notes,
        bpm,
        tuning: opts.tuning,
    })
}

pub fn render_ascii(tab: &Tab, cols: usize) -> String {
    if tab.notes.is_empty() {
        return "(sin notas)\n".to_string();
    }
    let mut out = format!("{} notas, bpm {:.1}, nivelado\n", tab.notes.len(), tab.bpm);
    let frets: Vec<(usize, i32)> = tab.notes.iter().map(|n| (n.string, n.fret)).collect();
    out.push_str(&export::ascii_tab(
        &frets,
        cols,
        export::DEFAULT_BEATS_PER_BAR,
    ));
    out
}

pub fn write_output(tab: &Tab, out_path: &str) -> Result<(), String> {
    let path = Path::new(out_path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("txt")
        .to_ascii_lowercase();
    match ext.as_str() {
        "mid" | "midi" => {
            let notes: Vec<export::Note> = tab
                .notes
                .iter()
                .map(|n| export::Note {
                    start: n.start,
                    dur: n.dur,
                    midi: n.midi,
                })
                .collect();
            export::export_midi(path, &notes, tab.bpm, 480).map_err(|e| format!("midi: {e}"))?;
        }
        "musicxml" | "xml" | "mxl" => {
            let notes: Vec<musicxml::Note> = tab
                .notes
                .iter()
                .map(|n| musicxml::Note {
                    start: n.start,
                    dur: n.dur,
                    midi: n.midi,
                })
                .collect();
            let xml = musicxml::export_musicxml(&notes, tab.bpm, 4);
            std::fs::write(path, xml).map_err(|e| format!("musicxml: {e}"))?;
        }
        "alphatex" | "atex" => {
            let notes: Vec<alphatex::TabNote> = tab
                .notes
                .iter()
                .map(|n| (n.start, n.dur, n.midi, n.string, n.fret))
                .collect();
            let at = alphatex::to_alphatex(&notes, tab.bpm);
            std::fs::write(path, at).map_err(|e| format!("alphatex: {e}"))?;
        }
        _ => {
            let txt = render_ascii(tab, 72);
            std::fs::write(path, txt).map_err(|e| format!("out: {e}"))?;
        }
    }
    Ok(())
}

pub fn cli_tab(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err(
            "uso: basstab tab song_bass.wav [--level easy|normal|hard] [--out archivo]".into(),
        );
    }
    let mut wav: Option<String> = None;
    let mut level = Level::Normal;
    let mut out: Option<String> = None;
    let mut tuning = fretting::Tuning::eadg();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--level" => {
                i += 1;
                let v = args.get(i).ok_or("--level requiere easy|normal|hard")?;
                level = Level::parse(v).ok_or_else(|| format!("nivel desconocido: {v}"))?;
            }
            "--out" => {
                i += 1;
                out = Some(args.get(i).ok_or("--out requiere ruta")?.clone());
            }
            "--tuning" => {
                i += 1;
                let v = args.get(i).ok_or("--tuning requiere eadg|dadg|beadg")?;
                tuning = match v.to_ascii_lowercase().as_str() {
                    "eadg" => fretting::Tuning::eadg(),
                    "dadg" => fretting::Tuning::dadg(),
                    "beadg" => fretting::Tuning::beadg(),
                    _ => return Err(format!("tuning desconocido: {v}")),
                };
            }
            s if s.starts_with('-') => return Err(format!("flag desconocido: {s}")),
            s => {
                if wav.is_some() {
                    return Err(format!("argumento extra: {s}"));
                }
                wav = Some(s.to_string());
            }
        }
        i += 1;
    }
    let wav = wav.ok_or("falta el wav de bajo")?;
    let tab = run(&wav, Opts { level, tuning })?;
    match out {
        Some(p) => {
            write_output(&tab, &p)?;
            println!("ok: {} notas -> {}", tab.notes.len(), p);
        }
        None => {
            print!("{}", render_ascii(&tab, 24));
        }
    }
    Ok(())
}

#[allow(dead_code)]
pub fn to_eval_estimated(tab: &Tab) -> Vec<eval::EvalNote> {
    tab.notes
        .iter()
        .map(|n| eval::EvalNote::with_tab(n.start as f64, n.midi, n.string, n.fret))
        .collect()
}

#[allow(dead_code)]
pub fn reference_from_synth(
    notes: &[synth::Note],
    tuning: &fretting::Tuning,
) -> Vec<eval::EvalNote> {
    let cfg = fretting::Config::with_tuning(tuning.clone());
    let fnotes: Vec<fretting::Note> = notes
        .iter()
        .map(|n| fretting::Note {
            start: n.start,
            dur: n.dur,
            midi: n.midi,
        })
        .collect();
    let positions = cfg.assign(&fnotes);
    notes
        .iter()
        .zip(positions.iter())
        .map(|(n, p)| eval::EvalNote::with_tab(n.start as f64, n.midi, p.string, p.fret))
        .collect()
}

#[allow(dead_code)]
pub fn synth_riff_reference_and_samples() -> (Vec<synth::Note>, Vec<f32>, u32) {
    let cfg = synth::SynthConfig::default();
    let notes = synth::riff_another_one();
    let samples = synth::render(&notes, &cfg);
    (notes, samples, cfg.sample_rate)
}
