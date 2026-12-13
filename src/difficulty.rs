//! Simplificador de dificultad easy/normal/hard (src/difficulty.rs).
//!
//! Módulo standalone: `main.rs` no lo declara; los tests lo incluyen con
//! `#[path = "../src/difficulty.rs"]`. Sin dependencias (std only).
//!
//! Reglas (docs/MEGA-PLAN.md §6, §7 y informe oc-deepseek §5):
//! - easy: span ≤ 4, salto (max step de semitonos) ≤ 5; se quitan notas
//!   de paso (`dur < MIN_DUR`) y de baja confianza (`conf < CONF_MIN`);
//!   si el traste natural de una nota > 12 se sube una octava (`midi += 12`).
//! - normal: span ≤ 5, salto ≤ 7.
//! - hard: sin filtros (se conservan todas las notas).
//! - `span` = max(midi) - min(midi); `salto`/`max_jump` = mayor diferencia
//!   de semitonos entre notas consecutivas.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start: f32,
    pub dur: f32,
    pub midi: i32,
}

/// Nota detectada con confianza (p. ej. claridad YIN).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detected {
    pub note: Note,
    pub conf: f32,
}

pub const CONF_MIN: f32 = 0.5;
pub const MIN_DUR: f32 = 0.1;
pub const OCTAVE_FRET: i32 = 12;

const OPEN: [i32; 4] = [28, 33, 38, 43]; // E1 A1 D2 G2
const MAX_FRET: i32 = 20;

/// Niveles de dificultad con sus límites.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Easy,
    Normal,
    Hard,
}

impl Level {
    /// (max_span, max_salto) exigidos; hard no limita (i32::MAX).
    pub fn limits(&self) -> (i32, i32) {
        match self {
            Level::Easy => (4, 5),
            Level::Normal => (5, 7),
            Level::Hard => (i32::MAX, i32::MAX),
        }
    }

    /// hard no aplica cortes (sin filtros).
    pub fn cuts(&self) -> bool {
        !matches!(self, Level::Hard)
    }

    /// ¿el nivel permite el metrico?
    pub fn allows(&self, m: &DifficultyMetric) -> bool {
        match self {
            Level::Easy => m.span <= 4 && m.max_jump <= 5,
            Level::Normal => m.span <= 5 && m.max_jump <= 7,
            Level::Hard => true,
        }
    }
}

/// Traste natural (el menor válido en EADG); None si la nota no cabe.
pub fn traste(midi: i32) -> Option<i32> {
    (0..OPEN.len())
        .filter_map(|s| {
            let f = midi - OPEN[s];
            (0..=MAX_FRET).contains(&f).then_some(f)
        })
        .min()
}

/// span = max(midi) - min(midi) sobre las notas dadas.
pub fn span(notes: &[Note]) -> i32 {
    if notes.is_empty() {
        return 0;
    }
    let mut min = i32::MAX;
    let mut max = i32::MIN;
    for n in notes {
        min = min.min(n.midi);
        max = max.max(n.midi);
    }
    max - min
}

/// max_jump = mayor diferencia de semitonos entre notas consecutivas.
pub fn max_jump(notes: &[Note]) -> i32 {
    let mut best = 0;
    for w in notes.windows(2) {
        best = best.max((w[1].midi - w[0].midi).abs());
    }
    best
}

/// Métrica de dificultad de la simplificación: span y salto máximo del
/// resultado, más cuántas notas se quitaron y cuántas subieron octava.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DifficultyMetric {
    pub span: i32,
    pub max_jump: i32,
    pub octaves_raised: usize,
    pub removed: usize,
}

/// Métrica de dificultad de `s` (el resultado de `simplify`).
pub fn metric(s: &Simplified) -> DifficultyMetric {
    DifficultyMetric {
        span: span(&s.notes),
        max_jump: max_jump(&s.notes),
        octaves_raised: s.octaves_raised,
        removed: s.removed,
    }
}

/// Resultado de simplificar: notas finales y cuántas se quitaron /
/// cuántas notas subieron una octava.
#[derive(Clone, Debug, PartialEq)]
pub struct Simplified {
    pub notes: Vec<Note>,
    pub removed: usize,
    pub octaves_raised: usize,
}

/// Sube una octava a las notas cuyo traste natural > `OCTAVE_FRET`.
/// Devuelve el número de notas modificadas.
fn raise_octave(notes: &mut [Note]) -> usize {
    let mut raised = 0;
    for n in notes.iter_mut() {
        if let Some(f) = traste(n.midi) {
            if f > OCTAVE_FRET {
                n.midi += 12;
                raised += 1;
            }
        }
    }
    raised
}

/// Nota segunda de la pareja consecutiva con mayor salto; None si no hay par.
fn max_jump_pair(notes: &[Note]) -> Option<usize> {
    let mut best: Option<(i32, usize)> = None;
    for i in 0..notes.len().saturating_sub(1) {
        let d = (notes[i + 1].midi - notes[i].midi).abs();
        match best {
            Some((bd, _)) if d <= bd => {}
            _ => best = Some((d, i + 1)),
        }
    }
    best.map(|(_, i)| i)
}

/// Simplifica las notas detectadas para el nivel dado.
///
/// Orden: (1) cortes (solo easy/normal): notas de paso (`dur < MIN_DUR`)
/// y de baja confianza (`conf < CONF_MIN`); (2) subir octava si el traste
/// natural > 12; (3) recorte hasta que span y salto cumplan el nivel.
pub fn simplify(dets: &[Detected], level: Level) -> Simplified {
    // (1) cortes
    let filter_cuts = level.cuts();
    let mut kept: Vec<Note> = Vec::new();
    let mut removed = 0usize;
    for d in dets {
        if filter_cuts && (d.conf < CONF_MIN || d.note.dur < MIN_DUR) {
            removed += 1;
            continue;
        }
        kept.push(d.note);
    }
    // (2) subir octava si traste > 12
    let octaves_raised = raise_octave(&mut kept);
    // (3) recorte hasta cumplir span/salto del nivel
    let (max_span, max_salto) = level.limits();
    loop {
        if span(&kept) <= max_span && max_jump(&kept) <= max_salto {
            break;
        }
        if span(&kept) > max_span {
            // quitar la nota de midi más grave
            match (0..kept.len()).min_by_key(|&i| kept[i].midi) {
                Some(i) => {
                    kept.remove(i);
                    removed += 1;
                }
                None => break,
            }
        } else if max_jump(&kept) > max_salto {
            // quitar la nota segunda de la pareja con mayor salto
            match max_jump_pair(&kept) {
                Some(i) => {
                    kept.remove(i);
                    removed += 1;
                }
                None => break,
            }
        } else {
            break;
        }
    }
    Simplified {
        notes: kept,
        removed,
        octaves_raised,
    }
}
