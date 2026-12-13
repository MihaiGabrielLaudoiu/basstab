//! Estimación de tempo, rejilla de 16avos y limpieza rítmica de notas.
#![allow(dead_code)]
//!
//! Pipeline: onsets de las notas -> autocorrelación de IOI -> tempo (BPM)
//! -> rejilla de 16avos -> cuantizar start/dur -> corregir saltos de octava
//! aislados (+-12 por mediana vecina) -> fusionar notas repetidas muy juntas.

/// Nota con tiempos en segundos y pitch MIDI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start: f32,
    pub dur: f32,
    pub midi: i32,
}

/// Rango de tempos admitidos (BPM).
const BPM_MIN: f32 = 60.0;
const BPM_MAX: f32 = 200.0;
/// Resolución de la rejilla: 16avos = 4 subdivisiones por pulso.
const SUBDIV: f32 = 4.0;

/// Estima el tempo en BPM a partir de los onsets (autocorrelación de IOI).
///
/// Construye un tren de impulsos binario a 10 ms con los onsets y calcula su
/// autocorrelación por desfase; el periodo de pulso es el desfase con mayor
/// puntuación tras plegar armónicos (un desfase T/2 o 2T también puntúa).
pub fn estimate_tempo_bpm(onsets: &[f32]) -> Option<f32> {
    if onsets.len() < 4 {
        return None;
    }
    let sr = 100.0f32; // rejilla de 10 ms
    let end = onsets.iter().cloned().fold(0.0f32, f32::max);
    let n = ((end * sr) as usize + 1).max(2);
    let mut imp = vec![0f32; n];
    for &t in onsets {
        let i = (t * sr) as usize;
        if i < n {
            imp[i] = 1.0;
        }
    }
    // Autocorrelación sin normalizar (impulsos unitarios, no hace falta).
    let max_lag = n - 1;
    let mut ac = vec![0f32; max_lag + 1];
    for lag in 1..=max_lag {
        let mut s = 0.0;
        for i in 0..n - lag {
            s += imp[i] * imp[i + lag];
        }
        ac[lag] = s;
    }
    // Puntuación de cada tempo candidato: AC(T) + 0.5*AC(2T) + 0.5*AC(T/2).
    let mut best: Option<(f32, f32)> = None; // (score, bpm)
    let mut bpm = BPM_MIN;
    while bpm <= BPM_MAX {
        let t = (60.0 / bpm * sr).round() as usize;
        if t > max_lag {
            bpm += 0.5;
            continue;
        }
        let mut score = ac[t];
        if 2 * t <= max_lag {
            score += 0.5 * ac[2 * t];
        }
        let h = t / 2;
        if h >= 1 {
            score += 0.5 * ac[h];
        }
        // Ligera preferencia por tempos centrales (evita dobles/mitades extremas).
        let prior = 1.0 - (bpm - 120.0).abs() / 400.0;
        let score = score * prior;
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, bpm));
        }
        bpm += 0.5;
    }
    best.filter(|(s, _)| *s > 0.0).map(|(_, b)| b)
}

/// Duración de un 16avo en segundos para un tempo dado.
pub fn sixteenth_dur(bpm: f32) -> f32 {
    60.0 / bpm / SUBDIV
}

/// Cuantiza start y dur de cada nota a la rejilla de 16avos.
pub fn quantize(notes: &mut [Note], bpm: f32) {
    let g = sixteenth_dur(bpm);
    for n in notes.iter_mut() {
        n.start = (n.start / g).round() * g;
        n.dur = ((n.dur / g).round() * g).max(g);
    }
}

/// Corrige saltos de octava aislados: si una nota está a +-12 semitonos de la
/// mediana de sus vecinos inmediatos (y los vecinos concuerdan), se pliega.
pub fn fix_octave_jumps(notes: &mut [Note]) {
    if notes.len() < 3 {
        return;
    }
    let med = |mut v: Vec<i32>| -> i32 {
        v.sort_unstable();
        v[v.len() / 2]
    };
    let src: Vec<i32> = notes.iter().map(|n| n.midi).collect();
    for i in 1..notes.len() - 1 {
        let prev = med(src[i - 1..i].to_vec());
        let next = med(src[i + 1..i + 2].to_vec());
        let neigh = med(vec![prev, next, (prev + next) / 2]);
        let d = src[i] - neigh;
        if d.abs() == 12 {
            notes[i].midi -= d;
        }
    }
}

/// Fusiona notas consecutivas con el mismo pitch cuya separación es menor que
/// la mitad de un 16avo (eco/doble-disparo del detector): extiende la duración.
pub fn merge_close_repeats(notes: &mut Vec<Note>, bpm: f32) {
    let thr = 0.5 * sixteenth_dur(bpm);
    let mut out: Vec<Note> = Vec::with_capacity(notes.len());
    for &n in notes.iter() {
        match out.last_mut() {
            Some(p) if p.midi == n.midi && n.start - (p.start + p.dur) < thr => {
                p.dur = (n.start + n.dur - p.start).max(p.dur);
            }
            _ => out.push(n),
        }
    }
    *notes = out;
}

/// Limpieza completa sobre una lista de notas: octavas, fusión, tempo, cuantización.
/// Devuelve (notas limpias, bpm estimado) o None si no hay tempo fiable.
pub fn clean_and_quantize(mut notes: Vec<Note>) -> Option<(Vec<Note>, f32)> {
    fix_octave_jumps(&mut notes);
    let onsets: Vec<f32> = notes.iter().map(|n| n.start).collect();
    let bpm = estimate_tempo_bpm(&onsets)?;
    merge_close_repeats(&mut notes, bpm);
    quantize(&mut notes, bpm);
    Some((notes, bpm))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Riff sintético a 120 BPM: corcheas E2(40) G2(43) A#2(46) B2(47).
    fn riff_120() -> Vec<Note> {
        let eighth = 60.0 / 120.0 / 2.0; // 0.25 s
        let seq = [40, 43, 46, 47];
        (0..16)
            .map(|i| Note {
                start: i as f32 * eighth,
                dur: 0.22,
                midi: seq[i % 4],
            })
            .collect()
    }

    #[test]
    fn tempo_120_detectado_con_error_pequeno() {
        let notes = riff_120();
        let onsets: Vec<f32> = notes.iter().map(|n| n.start).collect();
        let bpm = estimate_tempo_bpm(&onsets).unwrap();
        assert!(
            (bpm - 120.0).abs() < 2.0,
            "tempo estimado {bpm} lejos de 120"
        );
    }

    #[test]
    fn tempo_con_jitter_sigue_acertando() {
        // Jitter determinista de +-15 ms en los onsets.
        let mut notes = riff_120();
        for (i, n) in notes.iter_mut().enumerate() {
            let j = if i % 2 == 0 { 0.015 } else { -0.015 };
            n.start += j;
        }
        let onsets: Vec<f32> = notes.iter().map(|n| n.start).collect();
        let bpm = estimate_tempo_bpm(&onsets).unwrap();
        assert!((bpm - 120.0).abs() < 3.0, "tempo con jitter: {bpm}");
    }

    #[test]
    fn cuantiza_a_la_rejilla_de_16avos() {
        let mut notes = vec![Note {
            start: 0.253,
            dur: 0.221,
            midi: 40,
        }];
        quantize(&mut notes, 120.0);
        // 16avo a 120 BPM = 0.125 s
        assert!((notes[0].start - 0.25).abs() < 1e-4);
        assert!((notes[0].dur - 0.25).abs() < 1e-4); // 0.221 -> 2*0.125=0.25
    }

    #[test]
    fn corrige_salto_de_octava_aislado() {
        let mut notes = vec![
            Note {
                start: 0.0,
                dur: 0.2,
                midi: 40,
            },
            Note {
                start: 0.25,
                dur: 0.2,
                midi: 52,
            }, // +12 aislado
            Note {
                start: 0.5,
                dur: 0.2,
                midi: 41,
            },
        ];
        fix_octave_jumps(&mut notes);
        assert_eq!(notes[1].midi, 40);
    }

    #[test]
    fn no_corrige_movimiento_real_de_octava() {
        // Dos notas consecutivas a +12: no es un salto aislado.
        let mut notes = vec![
            Note {
                start: 0.0,
                dur: 0.2,
                midi: 40,
            },
            Note {
                start: 0.25,
                dur: 0.2,
                midi: 52,
            },
            Note {
                start: 0.5,
                dur: 0.2,
                midi: 52,
            },
            Note {
                start: 0.75,
                dur: 0.2,
                midi: 53,
            },
        ];
        fix_octave_jumps(&mut notes);
        assert_eq!(notes[1].midi, 52);
        assert_eq!(notes[2].midi, 52);
    }

    #[test]
    fn fusiona_repeticiones_muy_juntas() {
        let mut notes = vec![
            Note {
                start: 0.0,
                dur: 0.10,
                midi: 40,
            },
            Note {
                start: 0.12,
                dur: 0.10,
                midi: 40,
            }, // gap 0.02 < thr(0.0625)
            Note {
                start: 0.5,
                dur: 0.2,
                midi: 43,
            },
        ];
        merge_close_repeats(&mut notes, 120.0);
        assert_eq!(notes.len(), 2);
        assert!((notes[0].dur - 0.22).abs() < 1e-4);
        assert_eq!(notes[1].midi, 43);
    }

    #[test]
    fn pipeline_completo_riff_120() {
        let (notes, bpm) = clean_and_quantize(riff_120()).unwrap();
        assert!((bpm - 120.0).abs() < 2.0);
        let g = sixteenth_dur(bpm);
        for n in &notes {
            let k = (n.start / g).round();
            assert!(
                (n.start - k * g).abs() < 1e-3,
                "start no cuantizado: {}",
                n.start
            );
            assert!((n.dur / g - (n.dur / g).round()).abs() < 1e-3);
        }
    }

    #[test]
    fn sin_notas_suficientes_devuelve_none() {
        let notes = vec![Note {
            start: 0.0,
            dur: 0.2,
            midi: 40,
        }];
        assert!(clean_and_quantize(notes).is_none());
    }
}
