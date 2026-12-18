//! Validacion contra tabs reales de un JSONL propio (artist, title, tab_text).
//!
//! La tab no trae tiempos: se comparan SECUENCIAS de notas (MIDI) con LCS
//! exacto, plegado a pitch-class y con tolerancia +-1 semitono. Ademas se
//! estima el offset de transposicion mas probable con un histograma de
//! diferencias `pipeline - tab`.

use serde::Serialize;

use crate::pipeline::{self, Opts};

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub artist: String,
    pub title: String,
    pub n_ref: usize,
    pub n_est: usize,
    pub lcs_exact: usize,
    pub sim_exact: f64,
    pub lcs_pitch_class: usize,
    pub sim_pitch_class: f64,
    pub lcs_semitone: usize,
    pub sim_semitone: f64,
    pub transpose_offset: i32,
    pub transpose_share: f64,
    pub lcs_transposed: usize,
    pub sim_transposed: f64,
    pub tab_cover: f64,
    pub octave_share: f64,
}

/// LCS entre dos secuencias con un criterio de igualdad arbitrario.
pub fn lcs_len_by<T, F>(a: &[T], b: &[T], eq: F) -> usize
where
    F: Fn(&T, &T) -> bool,
{
    if a.is_empty() || b.is_empty() {
        return 0;
    }
    let mut prev = vec![0usize; b.len() + 1];
    let mut cur = vec![0usize; b.len() + 1];
    for x in a {
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = if eq(x, y) {
                prev[j] + 1
            } else {
                prev[j + 1].max(cur[j])
            };
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Cobertura de la secuencia estimada: `lcs / n_est`.
///
/// La tab cubre la cancion completa y el audio solo el fragmento evaluado,
/// asi que normalizar por `n_ref` diluiria la similitud por diseno.
pub fn coverage(lcs: usize, n_est: usize) -> f64 {
    if n_est == 0 {
        return if lcs == 0 { 0.0 } else { 1.0 };
    }
    lcs as f64 / n_est as f64
}

/// Histograma de diferencias `est - ref` sobre todos los pares; la tab no
/// trae tiempos, asi que se usa la moda como transposicion mas probable.
pub fn pair_diffs(est: &[i32], reference: &[i32]) -> Vec<i32> {
    let mut out = Vec::with_capacity(est.len() * reference.len());
    for &e in est {
        for &r in reference {
            out.push(e - r);
        }
    }
    out
}

/// Moda del histograma de diferencias; empates -> valor de menor magnitud.
/// Devuelve (offset, fraccion sobre el total de diferencias).
pub fn transposition_mode(est: &[i32], reference: &[i32]) -> (i32, f64) {
    let diffs = pair_diffs(est, reference);
    let mut hist: std::collections::HashMap<i32, usize> = std::collections::HashMap::new();
    for &d in &diffs {
        *hist.entry(d).or_insert(0) += 1;
    }
    let Some((&off, &count)) = hist
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then((b.0).abs().cmp(&(a.0).abs())))
    else {
        return (0, 0.0);
    };
    (off, count as f64 / diffs.len().max(1) as f64)
}

/// Fraccion de diferencias que son multiplos de 12 (sospecha de octava).
pub fn octave_share(offsets: &[i32]) -> f64 {
    if offsets.is_empty() {
        return 0.0;
    }
    let n = offsets.iter().filter(|&&d| d != 0 && d % 12 == 0).count();
    n as f64 / offsets.len() as f64
}

fn report_from_midis(artist: &str, title: &str, reference: &[i32], est: &[i32]) -> Report {
    let eq_exact = |a: &i32, b: &i32| a == b;
    let eq_pc = |a: &i32, b: &i32| a.rem_euclid(12) == b.rem_euclid(12);
    let eq_semi = |a: &i32, b: &i32| (a - b).abs() <= 1;

    let lcs_exact = lcs_len_by(est, reference, eq_exact);
    let lcs_pitch_class = lcs_len_by(est, reference, eq_pc);
    let lcs_semitone = lcs_len_by(est, reference, eq_semi);

    let (offset, share) = transposition_mode(est, reference);
    let shifted: Vec<i32> = est.iter().map(|m| m - offset).collect();
    let lcs_transposed = lcs_len_by(&shifted, reference, eq_exact);

    let offs = pair_diffs(est, reference);

    Report {
        artist: artist.to_string(),
        title: title.to_string(),
        n_ref: reference.len(),
        n_est: est.len(),
        lcs_exact,
        sim_exact: coverage(lcs_exact, est.len()),
        lcs_pitch_class,
        sim_pitch_class: coverage(lcs_pitch_class, est.len()),
        lcs_semitone,
        sim_semitone: coverage(lcs_semitone, est.len()),
        transpose_offset: offset,
        transpose_share: share,
        lcs_transposed,
        sim_transposed: coverage(lcs_transposed, est.len()),
        tab_cover: coverage(lcs_exact, reference.len()),
        octave_share: octave_share(&offs),
    }
}

/// Compara el pipeline sobre samples con una secuencia de referencia.
pub fn validate_samples(
    mono: &[f32],
    sr: f32,
    reference: &[i32],
    opts: Opts,
    artist: &str,
    title: &str,
) -> Result<Report, String> {
    let tab = pipeline::run_from_samples(mono, sr, opts)?;
    let est: Vec<i32> = tab.notes.iter().map(|n| n.midi).collect();
    Ok(report_from_midis(artist, title, reference, &est))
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

/// Entrada de un JSONL de tabs (una cancion por linea).
#[derive(serde::Deserialize)]
pub struct TabEntry {
    pub artist: String,
    pub title: String,
    pub tab_text: String,
}

/// Carga la entrada `index` (0-based) del JSONL de tabs.
pub fn load_tab(path: &str, index: usize) -> Result<TabEntry, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("tab-jsonl: {e}"))?;
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let line = lines
        .get(index)
        .ok_or_else(|| format!("indice {index} fuera de rango ({} tabs)", lines.len()))?;
    serde_json::from_str(line).map_err(|e| format!("tab-jsonl linea {index}: {e}"))
}

/// Referencia MIDI (secuencia) desde el texto de la tab.
pub fn reference_midis(tab_text: &str) -> Result<Vec<i32>, String> {
    let parsed = crate::tabparse::parse_tab(tab_text)?;
    if parsed.notes.is_empty() {
        return Err("la tab no tiene notas".into());
    }
    Ok(parsed.notes.iter().map(|n| n.midi).collect())
}

/// Valida un wav de bajo contra una entrada del JSONL.
pub fn validate(
    bass_wav: &str,
    tab_jsonl: &str,
    index: usize,
    opts: Opts,
) -> Result<Report, String> {
    let entry = load_tab(tab_jsonl, index)?;
    let reference = reference_midis(&entry.tab_text)?;
    let (mono, sr) = read_mono(bass_wav)?;
    validate_samples(&mono, sr, &reference, opts, &entry.artist, &entry.title)
}

pub fn print_report(rep: &Report) {
    println!("{} - {}", rep.artist, rep.title);
    println!("notas tab={} pipeline={}", rep.n_ref, rep.n_est);
    println!(
        "LCS exacto       : {:>5}  sim={:.3} (LCS/n_est)",
        rep.lcs_exact, rep.sim_exact
    );
    println!(
        "LCS pitch-class  : {:>5}  sim={:.3}",
        rep.lcs_pitch_class, rep.sim_pitch_class
    );
    println!(
        "LCS +-1 semitono : {:>5}  sim={:.3}",
        rep.lcs_semitone, rep.sim_semitone
    );
    println!(
        "offset probable  : {:>+3} semitonos ({:.1}% del histograma)",
        rep.transpose_offset,
        rep.transpose_share * 100.0
    );
    println!(
        "LCS transpuesto  : {:>5}  sim={:.3}",
        rep.lcs_transposed, rep.sim_transposed
    );
    println!("diferencias de octava: {:.1}%", rep.octave_share * 100.0);
    if let Ok(json) = serde_json::to_string(rep) {
        println!("RESULT {json}");
    }
}

pub fn print_tsv(rep: &Report) {
    println!(
        "{}\t{}\t{}\t{}\t{:.4}\t{:.4}\t{:.4}\t{:+}\t{:.4}\t{:.4}\t{:.4}",
        rep.artist,
        rep.title,
        rep.n_ref,
        rep.n_est,
        rep.sim_exact,
        rep.sim_pitch_class,
        rep.sim_semitone,
        rep.transpose_offset,
        rep.sim_transposed,
        rep.tab_cover,
        rep.octave_share
    );
}

pub fn cli_validate(args: &[String]) -> Result<(), String> {
    let mut level = pipeline::Level::Normal;
    let mut tsv = false;
    let mut wav: Option<String> = None;
    let mut jsonl: Option<String> = None;
    let mut index: usize = 0;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--tsv" => tsv = true,
            "--tab-jsonl" => {
                i += 1;
                jsonl = Some(args.get(i).ok_or("--tab-jsonl requiere ruta")?.clone());
            }
            "--index" => {
                i += 1;
                let v = args.get(i).ok_or("--index requiere un numero")?;
                index = v.parse().map_err(|_| format!("--index invalido: {v}"))?;
            }
            "--level" => {
                i += 1;
                let v = args.get(i).ok_or("--level requiere easy|normal|hard")?;
                level =
                    pipeline::Level::parse(v).ok_or_else(|| format!("nivel desconocido: {v}"))?;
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
    let jsonl = jsonl.ok_or("falta --tab-jsonl <file>")?;
    let rep = validate(
        &wav,
        &jsonl,
        index,
        Opts {
            level,
            tuning: crate::fretting::Tuning::eadg(),
        },
    )?;
    if tsv {
        print_tsv(&rep);
    } else {
        print_report(&rep);
    }
    Ok(())
}
