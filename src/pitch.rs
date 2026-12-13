//! Detector de notas mejorado a partir de samples mono f32.
//!
//! Misma idea que `detect_notes` de `main.rs`, con mejoras:
//! 1. Filtro pasa-banda de 30-400 Hz (cascada: highpass en MIN_HZ y lowpass en MAX_HZ).
//! 2. YIN con umbral adaptativo: se busca el mínimo global de la función CMND
//!    sobre los retardos válidos (30-400 Hz); la voz exige que el mínimo quede
//!    claramente por debajo de la mediana de la curva.
//! 3. Onsets por energía: umbral adaptativo respecto al pico de energía.
//! 4. Histeresis de confianza: entrada con confianza >= CONF_ENTER, salida
//!    cuando la confianza queda por debajo de CONF_EXIT durante HYS_FRAMES frames.
//! 5. Corrección de octava: las frecuencias de una nota se recortan a su base
//!    común (el modo) cuando todas son armónicos enteros de ella.

/// Frecuencia mínima del filtro / rango de YIN.
pub const MIN_HZ: f32 = 30.0;
/// Frecuencia máxima del filtro / rango de YIN.
pub const MAX_HZ: f32 = 400.0;

/// Nota detectada.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start: f32,
    pub dur: f32,
    pub midi: i32,
    /// Frecuencia base detectada (Hz); permite estimar/aplicar la afinación global.
    pub freq: f32,
}

/// MIDI (con redondeo) de una frecuencia, sin corrección de afinación.
pub fn midi_from_freq(freq: f32) -> i32 {
    (69.0 + 12.0 * ((freq / 440.0).log2())).round() as i32
}

/// Estima el offset medio de afinación en cents: mediana de la desviación
/// de cada F0 respecto a su semitono más cercano, limitada a ±50 cents.
/// Vacío o todo inválido -> 0.
pub fn estimate_tuning_cents(freqs: &[f32]) -> f32 {
    let mut cents: Vec<f32> = freqs
        .iter()
        .filter(|f| f.is_finite() && **f > 0.0)
        .map(|&f| {
            let m = 69.0 + 12.0 * ((f / 440.0).log2());
            (m - m.round()) * 100.0
        })
        .filter(|c| c.is_finite())
        .collect();
    if cents.is_empty() {
        return 0.0;
    }
    cents.sort_by(|a, b| a.partial_cmp(b).expect("valores no NaN"));
    median(&cents).clamp(-50.0, 50.0)
}

/// Reaplica el redondeo a MIDI tras corregir `cents` de afinación global.
pub fn retune(notes: &mut [Note], cents: f32) {
    let factor = 2f32.powf(-cents / 1200.0);
    for n in notes.iter_mut() {
        if n.freq > 0.0 {
            n.midi = midi_from_freq(n.freq * factor);
        }
    }
}

/// Confianza mínima para entrar en una nota.
const CONF_ENTER: f32 = 0.8;
/// Confianza mínima para mantener una nota abierta.
const CONF_EXIT: f32 = 0.5;
/// Frames consecutivos por debajo de CONF_EXIT que cierran una nota.
const HYS_FRAMES: usize = 2;
/// Duración mínima de una nota (s).
const MIN_DUR: f32 = 0.1;

/// Frame de análisis.
struct Frame {
    start: usize,
    energy: f32,
    conf: f32,
    freq: Option<f32>,
}

fn rms(frame: &[f32]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    let s: f32 = frame.iter().map(|v| v * v).sum();
    (s / frame.len() as f32).sqrt()
}

fn median(sorted: &[f32]) -> f32 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        0.5 * (sorted[n / 2 - 1] + sorted[n / 2])
    }
}

fn lp_onepole(x: &[f32], sr: f32, cutoff: f32) -> Vec<f32> {
    let a = (-2.0 * std::f32::consts::PI * cutoff / sr).exp();
    let mut y = Vec::with_capacity(x.len());
    let mut lp = 0.0f32;
    for &v in x {
        lp = a * lp + (1.0 - a) * v;
        y.push(lp);
    }
    y
}

/// Filtro pasa-banda 30-400 Hz: highpass en MIN_HZ (resta el lowpassed) y
/// lowpass en MAX_HZ.
pub fn bandpass(x: &[f32], sr: f32) -> Vec<f32> {
    let lpx = lp_onepole(x, sr, MIN_HZ);
    let hp: Vec<f32> = x.iter().zip(lpx.iter()).map(|(a, b)| a - b).collect();
    lp_onepole(&hp, sr, MAX_HZ)
}

/// YIN con umbral adaptativo. Devuelve `(freq, clarity)` o `None` si la
/// frame no tiene periodicidad concluyente en el rango 30-400 Hz.
pub fn yin_adaptive(frame: &[f32], sr: f32) -> Option<(f32, f32)> {
    let n = frame.len();
    if n < 8 {
        return None;
    }
    let w = n / 2;
    let tau_min = ((sr / MAX_HZ) as usize).max(1);
    let tau_max = ((sr / MIN_HZ) as usize).max(tau_min);
    if tau_max >= w || tau_max < tau_min {
        return None;
    }
    // Diferencia funcional.
    let mut d = vec![0.0f32; tau_max + 1];
    for tau in 1..=tau_max {
        let mut s = 0.0f32;
        for i in 0..w {
            let diff = frame[i] - frame[i + tau];
            s += diff * diff;
        }
        d[tau] = s;
    }
    // Función CMND (cumulative mean normalized difference).
    let mut cmnd = vec![1.0f32; tau_max + 1];
    let mut run = 0.0f32;
    for tau in 1..=tau_max {
        run += d[tau];
        cmnd[tau] = d[tau] * tau as f32 / run.max(1e-12);
    }
    // Umbral adaptativo: mediana de la curva sobre el rango válido.
    let mut vals: Vec<f32> = (tau_min..=tau_max).map(|t| cmnd[t]).collect();
    vals.sort_by(|a, b| a.partial_cmp(b).expect("valores no NaN"));
    let med = median(&vals);
    // Mínimo global de CMND en el rango válido.
    let mut best_tau = tau_min;
    let mut min_cmnd = f32::INFINITY;
    for (offset, &cm) in cmnd[tau_min..=tau_max].iter().enumerate() {
        let t = tau_min + offset;
        if cm < min_cmnd {
            min_cmnd = cm;
            best_tau = t;
        }
    }
    if min_cmnd > 0.5 * med {
        return None;
    }
    // Interpolación parabolica alrededor del mínimo.
    let tau = if best_tau > 0 && best_tau < tau_max {
        let a = cmnd[best_tau - 1];
        let b = cmnd[best_tau];
        let c = cmnd[best_tau + 1];
        let den = a - 2.0 * b + c;
        if den.abs() > 1e-9 {
            best_tau as f32 + 0.5 * (a - c) / den
        } else {
            best_tau as f32
        }
    } else {
        best_tau as f32
    };
    let tau = tau.max(1.0);
    let freq = sr / tau;
    let clarity = (1.0 - min_cmnd).clamp(0.0, 1.0);
    Some((freq, clarity))
}

/// Frecuencia dominante: el valor más frecuente (tol 1e-3).
fn dominant_freq(freqs: &[f32]) -> Option<f32> {
    if freqs.is_empty() {
        return None;
    }
    let mut best = freqs[0];
    let mut best_cnt = 0usize;
    for &f in freqs.iter() {
        let cnt = freqs.iter().filter(|&&g| (g - f).abs() < 1e-3).count();
        if cnt > best_cnt {
            best_cnt = cnt;
            best = f;
        }
    }
    Some(best)
}

/// Recorta las frecuencias a su base común: la base es el valor más
/// frecuente (modo) y las frecuencias que son armónicos enteros de ella se
/// recortan a ella (corrección de octava).
fn correct_octaves(freqs: &mut [f32]) {
    if freqs.is_empty() {
        return;
    }
    let base = match dominant_freq(freqs) {
        Some(b) => b,
        None => return,
    };
    for f in freqs.iter_mut() {
        let cur = *f;
        let k = (cur / base).round();
        if k >= 1.0 && (cur - k * base).abs() <= 0.05 * cur.max(1e-9) {
            *f = base;
        }
    }
}

/// Marca por frame si una nota (según histeresis de confianza) está abierta.
fn hysteresis_marks(seg: &[Frame]) -> Vec<bool> {
    let mut marks = vec![false; seg.len()];
    let mut in_note = false;
    let mut low = 0usize;
    for (k, fr) in seg.iter().enumerate() {
        if !in_note {
            if fr.conf >= CONF_ENTER {
                in_note = true;
                marks[k] = true;
            }
        } else if fr.conf >= CONF_EXIT {
            marks[k] = true;
        } else {
            low += 1;
            if low >= HYS_FRAMES {
                in_note = false;
                low = 0;
            }
        }
    }
    marks
}

/// Construye la nota a partir de los frames marcados en `s..=e`.
fn build_note(seg: &[Frame], s: usize, e: usize, sr: f32, hop: usize) -> Option<Note> {
    let mut freqs: Vec<f32> = Vec::new();
    for fr in &seg[s..=e] {
        if let Some(f) = fr.freq {
            freqs.push(f);
        }
    }
    if freqs.is_empty() {
        return None;
    }
    correct_octaves(&mut freqs);
    let base = match dominant_freq(&freqs) {
        Some(b) if b > 0.0 => b,
        _ => return None,
    };
    let midi = midi_from_freq(base);
    let start = seg[s].start as f32 / sr;
    let dur = ((e - s + 1) as f32) * (hop as f32) / sr;
    if dur < MIN_DUR || !(28..=67).contains(&midi) {
        return None;
    }
    Some(Note {
        start,
        dur,
        midi,
        freq: base,
    })
}

/// Detector de notas sobre samples mono f32.
///
/// Pipeline: bandpass 30-400 Hz -> frames de `win` muestras con salto `hop`
/// -> onsets por energía -> histeresis de confianza -> corrección de octava.
pub fn detect_notes(x: &[f32], sr: f32) -> Vec<Note> {
    if x.len() < 16 {
        return Vec::new();
    }
    let xb = bandpass(x, sr);
    let win = ((0.093 * sr) as usize).max(64);
    let hop = ((0.01 * sr) as usize).max(1);
    // Frames.
    let mut frames: Vec<Frame> = Vec::new();
    let mut pos = 0usize;
    while pos + win <= xb.len() {
        let f = &xb[pos..pos + win];
        let energy = rms(f);
        let (freq, conf) = match yin_adaptive(f, sr) {
            Some((fr, c)) => (Some(fr), c),
            None => (None, 0.0),
        };
        frames.push(Frame {
            start: pos,
            energy,
            conf,
            freq,
        });
        pos += hop;
    }
    if frames.is_empty() {
        return Vec::new();
    }
    // Umbral de energía adaptativo (respecto al pico).
    let peak = frames.iter().map(|f| f.energy).fold(0.0f32, f32::max);
    if peak <= 0.0 {
        return Vec::new();
    }
    let e_thr = 0.1 * peak;
    // Segmentos por energía y notas dentro de cada segmento.
    let mut notes = Vec::new();
    let mut i = 0usize;
    while i < frames.len() {
        if frames[i].energy > e_thr {
            let mut j = i;
            while j < frames.len() && frames[j].energy > e_thr {
                j += 1;
            }
            let seg = &frames[i..j];
            let marks = hysteresis_marks(seg);
            let mut k = 0usize;
            while k < seg.len() {
                if marks[k] {
                    let s = k;
                    while k < seg.len() && marks[k] {
                        k += 1;
                    }
                    if let Some(note) = build_note(seg, s, k - 1, sr, hop) {
                        notes.push(note);
                    }
                } else {
                    k += 1;
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    notes
}
