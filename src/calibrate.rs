//! Calibracion contra ground truth: F1 estricto / pitch-class / +-1 semitono
//! (emparejamiento voraz como `eval`, con tolerancia de onset configurable),
//! alineacion por desfase global (mediana) y desviacion de afinacion en cents
//! medida re-estimando la frecuencia de cada nota del pipeline con YIN.

use crate::eval::EvalNote;
use crate::pipeline::{self, Opts};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Score {
    pub tp: usize,
    pub fp: usize,
    pub fn_: usize,
    pub precision: f64,
    pub recall: f64,
    pub f1: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    pub offset_s: f64,
    pub strict: Score,
    pub pitch_class: Score,
    pub semitone: Score,
    pub n_est: usize,
    pub n_ref: usize,
    /// Desplazamiento medio (con signo) en cents frente a la rejilla A440.
    pub mean_cents: Option<f64>,
    pub mean_abs_cents: Option<f64>,
    pub cents_n: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PitchMode {
    Exact,
    PitchClass,
    WithinSemitone,
}

fn pitch_ok(mode: PitchMode, est: i32, r: i32) -> bool {
    match mode {
        PitchMode::Exact => est == r,
        PitchMode::PitchClass => est.rem_euclid(12) == r.rem_euclid(12),
        PitchMode::WithinSemitone => (est - r).abs() <= 1,
    }
}

/// Emparejamiento voraz por cercania (como `eval::evaluate`, pero con
/// tolerancia y criterio de pitch configurables). Devuelve Score + indices ref.
fn match_notes(
    est: &[EvalNote],
    reference: &[EvalNote],
    tol_s: f64,
    mode: PitchMode,
) -> (Score, Vec<Option<usize>>) {
    let mut order: Vec<usize> = (0..est.len()).collect();
    order.sort_by(|&a, &b| est[a].start_s.total_cmp(&est[b].start_s));
    let mut used = vec![false; reference.len()];
    let mut pairs: Vec<Option<usize>> = vec![None; est.len()];
    let mut tp = 0usize;
    for &ei in &order {
        let e = &est[ei];
        let mut best: Option<(usize, f64)> = None;
        for (ri, r) in reference.iter().enumerate() {
            if used[ri] || !pitch_ok(mode, e.midi, r.midi) {
                continue;
            }
            let dt = (e.start_s - r.start_s).abs();
            if dt <= tol_s + 1e-9 && best.is_none_or(|(_, d)| dt < d) {
                best = Some((ri, dt));
            }
        }
        if let Some((ri, _)) = best {
            used[ri] = true;
            pairs[ei] = Some(ri);
            tp += 1;
        }
    }
    let fp = est.len() - tp;
    let fn_ = reference.len() - tp;
    let p = if tp + fp > 0 {
        tp as f64 / (tp + fp) as f64
    } else {
        0.0
    };
    let r = if tp + fn_ > 0 {
        tp as f64 / (tp + fn_) as f64
    } else {
        0.0
    };
    let f1 = if est.is_empty() && reference.is_empty() {
        1.0
    } else if p + r == 0.0 {
        0.0
    } else {
        2.0 * p * r / (p + r)
    };
    (
        Score {
            tp,
            fp,
            fn_,
            precision: p,
            recall: r,
            f1,
        },
        pairs,
    )
}

/// Mejor desfase global: candidato `est-ref` (misma pitch-class, |d|<=3 s;
/// pitch-class y no exacta para que un salto de octava no rompa la
/// alineacion) que maximiza los matches tras desplazar; desfase = mediana
/// de los deltas de esos matches. Sin candidatos -> 0.
pub fn global_offset(est: &[EvalNote], reference: &[EvalNote], tol_s: f64) -> f64 {
    let mut candidates: Vec<f64> = Vec::new();
    for e in est {
        for r in reference {
            let d = e.start_s - r.start_s;
            if e.midi.rem_euclid(12) == r.midi.rem_euclid(12) && d.abs() <= 3.0 {
                candidates.push(d);
            }
        }
    }
    if candidates.is_empty() {
        return 0.0;
    }
    candidates.sort_by(|a, b| a.total_cmp(b));
    candidates.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let mut best: Option<(usize, f64)> = None;
    for &off in &candidates {
        let shifted: Vec<EvalNote> = est
            .iter()
            .map(|e| EvalNote::with_tab(e.start_s - off, e.midi, 0, 0))
            .collect();
        let (score, _) = match_notes(&shifted, reference, tol_s, PitchMode::PitchClass);
        if best.is_none_or(|(n, _)| score.tp > n) {
            best = Some((score.tp, off));
        }
    }
    let off = best.map_or(0.0, |(_, o)| o);
    let shifted: Vec<EvalNote> = est
        .iter()
        .map(|e| EvalNote::with_tab(e.start_s - off, e.midi, 0, 0))
        .collect();
    let (_, pairs) = match_notes(&shifted, reference, tol_s, PitchMode::PitchClass);
    let mut deltas: Vec<f64> = pairs
        .iter()
        .zip(est.iter())
        .filter_map(|(p, e)| p.map(|ri| e.start_s - reference[ri].start_s))
        .collect();
    if deltas.is_empty() {
        return off;
    }
    deltas.sort_by(|a, b| a.total_cmp(b));
    let n = deltas.len();
    if n % 2 == 1 {
        deltas[n / 2]
    } else {
        0.5 * (deltas[n / 2 - 1] + deltas[n / 2])
    }
}

/// Desviacion en cents de `freq` respecto a la rejilla de `midi` (A4=440).
pub fn cents_of(freq: f64, midi: i32) -> f64 {
    let grid = 440.0 * 2f64.powf((midi as f64 - 69.0) / 12.0);
    1200.0 * (freq / grid).log2()
}

pub fn mean_cents_from_freqs(pairs: &[(f64, i32)]) -> Option<(f64, f64, usize)> {
    if pairs.is_empty() {
        return None;
    }
    let cs: Vec<f64> = pairs.iter().map(|&(f, m)| cents_of(f, m)).collect();
    let mean = cs.iter().sum::<f64>() / cs.len() as f64;
    let abs = cs.iter().map(|c| c.abs()).sum::<f64>() / cs.len() as f64;
    Some((mean, abs, cs.len()))
}

/// Compara estimadas vs referencia (sin cents: `mean_cents=None`).
/// Alinea por desfase global antes de puntuar.
pub fn compare(est: &[EvalNote], reference: &[EvalNote], onset_tol_s: f64) -> Report {
    let offset = global_offset(est, reference, onset_tol_s);
    let shifted: Vec<EvalNote> = est
        .iter()
        .map(|e| {
            let mut x = *e;
            x.start_s -= offset;
            x
        })
        .collect();
    let (strict, _) = match_notes(&shifted, reference, onset_tol_s, PitchMode::Exact);
    let (pitch_class, _) = match_notes(&shifted, reference, onset_tol_s, PitchMode::PitchClass);
    let (semitone, _) = match_notes(&shifted, reference, onset_tol_s, PitchMode::WithinSemitone);
    Report {
        offset_s: offset,
        strict,
        pitch_class,
        semitone,
        n_est: est.len(),
        n_ref: reference.len(),
        mean_cents: None,
        mean_abs_cents: None,
        cents_n: 0,
    }
}

fn read_mono(path: &str) -> Result<(Vec<f32>, f32), String> {
    let mut r = hound::WavReader::open(path).map_err(|e| format!("wav: {e}"))?;
    let spec = r.spec();
    let ch = spec.channels.max(1) as usize;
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
    Ok((
        raw.chunks(ch)
            .map(|c| c.iter().sum::<f32>() / c.len() as f32)
            .collect(),
        spec.sample_rate as f32,
    ))
}

/// Cents medidos: para cada nota del tab, YIN sobre frames interiores del
/// intervalo (misma decimacion que `pipeline`), mediana de frecuencias.
fn measure_cents(mono: &[f32], sr: f32, tab: &pipeline::Tab) -> Vec<(f64, i32)> {
    let factor = ((sr / 22050.0).round() as usize).max(1);
    let sr_d = sr / factor as f32;
    let x: Vec<f32> = mono
        .chunks(factor)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    let xb = crate::pitch::bandpass(&x, sr_d);
    let win = ((0.093 * sr_d) as usize).max(64);
    let hop = ((0.01 * sr_d) as usize).max(1);
    let mut out = Vec::new();
    for n in &tab.notes {
        let mid_start = ((n.start + 0.03) * sr_d) as usize;
        let mid_end = (((n.start + n.dur - 0.03).max(n.start + 0.01)) * sr_d) as usize;
        let mut freqs: Vec<f64> = Vec::new();
        if mid_end > mid_start && mid_end >= win {
            let mut pos = mid_start;
            while pos + win <= mid_end.min(xb.len()) {
                if let Some((f, _)) = crate::pitch::yin_adaptive(&xb[pos..pos + win], sr_d) {
                    // Solo frames cercanos (sin salto de octava) a la nota.
                    let grid = 440.0f64 * 2f64.powf((n.midi - 69) as f64 / 12.0);
                    if (f as f64 / grid).log2().abs() * 1200.0 < 600.0 {
                        freqs.push(f as f64);
                    }
                }
                pos += hop;
            }
        }
        if !freqs.is_empty() {
            freqs.sort_by(|a, b| a.total_cmp(b));
            out.push((freqs[freqs.len() / 2], n.midi));
        }
    }
    out
}

/// Pipeline sobre samples + comparacion + cents.
pub fn calibrate_samples(
    mono: &[f32],
    sr: f32,
    reference: &[EvalNote],
    opts: Opts,
    onset_tol_s: f64,
) -> Result<Report, String> {
    let tab = pipeline::run_from_samples(mono, sr, opts)?;
    let est = pipeline::to_eval_estimated(&tab);
    let mut rep = compare(&est, reference, onset_tol_s);
    // Los cents se miden en el tiempo original de las notas (sin alinear):
    // el desfase global es de la referencia casera, no del audio.
    if let Some((mean, abs, n)) = mean_cents_from_freqs(&measure_cents(mono, sr, &tab)) {
        rep.mean_cents = Some(mean);
        rep.mean_abs_cents = Some(abs);
        rep.cents_n = n;
    }
    Ok(rep)
}

/// Ground truth: `eval::parse_ground_truth` si trae string/fret; si no
/// (fixture casero `another_one.json`: solo start/dur/midi), parser minimo.
fn parse_truth(json: &str) -> Result<Vec<EvalNote>, String> {
    match crate::eval::parse_ground_truth(json) {
        Ok(v) => Ok(v),
        Err(_) => {
            let num = |line: &str, key: &str| -> Option<f64> {
                let rest = line.split(key).nth(1)?;
                let s: String = rest
                    .trim_start_matches([' ', ':', '\t'])
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-'))
                    .collect();
                s.parse().ok()
            };
            let mut out = Vec::new();
            for line in json.lines().filter(|l| l.contains("\"start\"")) {
                let (Some(start), Some(midi)) = (num(line, "\"start\""), num(line, "\"midi\""))
                else {
                    return Err(format!("truth: linea sin start/midi: {line}"));
                };
                out.push(EvalNote::new(start, midi.round() as i32));
            }
            if out.is_empty() {
                return Err("truth: sin notas".into());
            }
            Ok(out)
        }
    }
}

/// Pipeline sobre wav + ground truth JSON (formato de `eval::parse_ground_truth`).
pub fn calibrate(
    bass_wav: &str,
    truth_json: &str,
    opts: Opts,
    onset_tol_s: f64,
) -> Result<Report, String> {
    let json = std::fs::read_to_string(truth_json).map_err(|e| format!("truth: {e}"))?;
    let reference = parse_truth(&json)?;
    let (mono, sr) = read_mono(bass_wav)?;
    calibrate_samples(&mono, sr, &reference, opts, onset_tol_s)
}

pub fn print_report(rep: &Report) {
    println!("notas estimadas={} referencia={}", rep.n_est, rep.n_ref);
    println!("desfase global (est-ref): {:.3} s", rep.offset_s);
    for (nombre, s) in [
        ("estricto      ", &rep.strict),
        ("pitch-class   ", &rep.pitch_class),
        ("+-1 semitono  ", &rep.semitone),
    ] {
        println!(
            "F1 {nombre}: {:.3} (P={:.3} R={:.3} TP={} FP={} FN={})",
            s.f1, s.precision, s.recall, s.tp, s.fp, s.fn_
        );
    }
    match (rep.mean_cents, rep.mean_abs_cents) {
        (Some(m), Some(a)) => {
            println!(
                "afinacion: media {:+.1} cents, |media| {:.1} cents (n={})",
                m, a, rep.cents_n
            )
        }
        _ => println!("afinacion: sin medidas (n=0)"),
    }
}

pub fn cli_calibrate(args: &[String]) -> Result<(), String> {
    let mut level = pipeline::Level::Normal;
    let mut onset_ms = 150.0f64;
    let mut pos: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--level" => {
                i += 1;
                let v = args.get(i).ok_or("--level requiere easy|normal|hard")?;
                level =
                    pipeline::Level::parse(v).ok_or_else(|| format!("nivel desconocido: {v}"))?;
            }
            "--onset-ms" => {
                i += 1;
                let v = args.get(i).ok_or("--onset-ms requiere milisegundos")?;
                onset_ms = v.parse().map_err(|_| format!("--onset-ms invalido: {v}"))?;
            }
            s if s.starts_with('-') => return Err(format!("flag desconocido: {s}")),
            s => pos.push(s.to_string()),
        }
        i += 1;
    }
    if pos.len() != 2 {
        return Err(
            "uso: basstab calibrate <bass.wav> <truth.json> [--level normal] [--onset-ms 150]"
                .into(),
        );
    }
    let rep = calibrate(
        &pos[0],
        &pos[1],
        Opts {
            level,
            tuning: crate::fretting::Tuning::eadg(),
        },
        onset_ms / 1000.0,
    )?;
    print_report(&rep);
    Ok(())
}
