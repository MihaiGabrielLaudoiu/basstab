//! Evaluacion estilo mir_eval: F1 de notas (onset +-50 ms, pitch exacto)
//! y acierto de cuerda/traste contra ground truth.
//!
//! Tipos propios y sin dependencias externas (el crate aun no usa serde):
//! el parser JSON acepta la forma fijada por el fixture
//! `tests/fixtures/eval_sample.json`:
//! `{"notes":[{"start":0.5,"midi":33,"string":1,"fret":0}, ...]}`
//! Cuerda (string): 0=E, 1=A, 2=D, 3=G (mismo orden que `OPEN` en main.rs).

/// Tolerancia de onset en segundos (mir_eval: +-50 ms).
pub const ONSET_TOL_S: f64 = 0.05;

/// Una nota, estimada o de referencia.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub struct EvalNote {
    pub start_s: f64,
    pub midi: i32,
    /// Cuerda 0..=3; `None` si solo se conoce el pitch (notas estimadas).
    pub string: Option<usize>,
    pub fret: Option<i32>,
}

impl EvalNote {
    pub fn new(start_s: f64, midi: i32) -> Self {
        Self {
            start_s,
            midi,
            string: None,
            fret: None,
        }
    }

    pub fn with_tab(start_s: f64, midi: i32, string: usize, fret: i32) -> Self {
        Self {
            start_s,
            midi,
            string: Some(string),
            fret: Some(fret),
        }
    }
}

/// Resultado de emparejar estimadas contra referencia.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub struct EvalReport {
    pub tp: usize,
    pub fp: usize,
    pub fn_: usize,
    pub precision: f64,
    pub recall: f64,
    pub f1: f64,
    /// TP cuyo cuerda/traste coinciden con la referencia.
    pub tab_correct: usize,
    /// TP con cuerda y traste conocidos en ambos lados.
    pub tab_total: usize,
    /// `tab_correct / tab_total`; 0.0 si `tab_total == 0`.
    pub tab_accuracy: f64,
}

/// F1 estilo mir_eval: un acierto exige pitch exacto y
/// `|onset_est - onset_ref| <= 50 ms`. Emparejamiento voraz por
/// cercania de onset (cada nota se usa una sola vez), determinista.
#[allow(dead_code)]
pub fn evaluate(estimated: &[EvalNote], reference: &[EvalNote]) -> EvalReport {
    let mut order: Vec<usize> = (0..estimated.len()).collect();
    order.sort_by(|&a, &b| estimated[a].start_s.total_cmp(&estimated[b].start_s));
    let mut used_ref = vec![false; reference.len()];
    let (mut tp, mut tab_correct, mut tab_total) = (0usize, 0usize, 0usize);

    for &ei in &order {
        let est = &estimated[ei];
        let mut best: Option<(usize, f64)> = None;
        for (ri, r) in reference.iter().enumerate() {
            if used_ref[ri] || r.midi != est.midi {
                continue;
            }
            let dt = (est.start_s - r.start_s).abs();
            if dt <= ONSET_TOL_S + 1e-9 && best.is_none_or(|(_, d)| dt < d) {
                best = Some((ri, dt));
            }
        }
        if let Some((ri, _)) = best {
            used_ref[ri] = true;
            tp += 1;
            let r = &reference[ri];
            if let ((Some(es), Some(ef)), (Some(rs), Some(rf))) =
                ((est.string, est.fret), (r.string, r.fret))
            {
                tab_total += 1;
                if es == rs && ef == rf {
                    tab_correct += 1;
                }
            }
        }
    }

    let fp = estimated.len() - tp;
    let fn_ = reference.len() - tp;
    let precision = ratio(tp, tp + fp);
    let recall = ratio(tp, tp + fn_);
    let f1 = if estimated.is_empty() && reference.is_empty() {
        1.0 // acuerdo vacio: nada que acertar ni que fallar
    } else if precision + recall == 0.0 {
        0.0
    } else {
        2.0 * precision * recall / (precision + recall)
    };
    EvalReport {
        tp,
        fp,
        fn_,
        precision,
        recall,
        f1,
        tab_correct,
        tab_total,
        tab_accuracy: ratio(tab_correct, tab_total),
    }
}

fn ratio(num: usize, den: usize) -> f64 {
    if den == 0 {
        0.0
    } else {
        num as f64 / den as f64
    }
}

/// Extrae el numero que sigue a `"key"` en cada objeto del array `notes`.
/// Parser minimo, suficiente para ground truths con esta forma.
#[allow(dead_code)]
pub fn parse_ground_truth(json: &str) -> Result<Vec<EvalNote>, String> {
    let mut starts = Vec::new();
    let mut midis = Vec::new();
    let mut strings = Vec::new();
    let mut frets = Vec::new();
    for line in json.lines() {
        if let Some(v) = number_after(line, "\"start\"") {
            starts.push(v);
        }
        if let Some(v) = number_after(line, "\"midi\"") {
            midis.push(v.round() as i32);
        }
        if let Some(v) = number_after(line, "\"string\"") {
            strings.push(v.round() as usize);
        }
        if let Some(v) = number_after(line, "\"fret\"") {
            frets.push(v.round() as i32);
        }
    }
    let n = starts.len();
    if !(midis.len() == n && strings.len() == n && frets.len() == n) {
        return Err(format!(
            "ground truth inconsistente: start={} midi={} string={} fret={}",
            n,
            midis.len(),
            strings.len(),
            frets.len()
        ));
    }
    Ok((0..n)
        .map(|i| EvalNote::with_tab(starts[i], midis[i], strings[i], frets[i]))
        .collect())
}

fn number_after(text: &str, key: &str) -> Option<f64> {
    let rest = text.split(key).nth(1)?;
    let num: String = rest
        .trim_start_matches([' ', ':', '\t'])
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '.' | '-'))
        .collect();
    num.parse().ok()
}
