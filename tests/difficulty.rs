//! Tests del módulo difficulty.
//!
//! Se incluye el módulo fuente con `#[path]` para compilarlo y testearlo
//! sin tocar `main.rs`.

#[path = "../src/difficulty.rs"]
mod difficulty;

use difficulty::*;

fn det(start: f32, dur: f32, midi: i32, conf: f32) -> Detected {
    Detected {
        note: Note { start, dur, midi },
        conf,
    }
}

fn note(start: f32, dur: f32, midi: i32) -> Note {
    Note { start, dur, midi }
}

#[test]
fn span_y_max_jump() {
    let a = [note(0.0, 0.2, 48), note(0.4, 0.2, 52)];
    assert_eq!(span(&a), 4);
    assert_eq!(max_jump(&a), 4);
    let b = [note(0.0, 0.2, 48), note(0.4, 0.2, 53)];
    assert_eq!(span(&b), 5);
    assert_eq!(max_jump(&b), 5);
    let c = [note(0.0, 0.2, 48), note(0.4, 0.2, 56)];
    assert_eq!(max_jump(&c), 8);
}

#[test]
fn traste_el_menor_valido() {
    assert_eq!(traste(43), Some(0));
    assert_eq!(traste(45), Some(2));
    assert_eq!(traste(48), Some(5));
    assert_eq!(traste(60), Some(17));
    assert_eq!(traste(64), None);
}

#[test]
fn cortes_para_easy() {
    // nota de paso (dur < 0.1), baja confianza (conf < 0.5) y nota válida
    let dts = [
        det(0.0, 0.05, 48, 0.9),
        det(0.5, 0.2, 50, 0.2),
        det(1.0, 0.2, 52, 0.9),
    ];
    let out = simplify(&dts, Level::Easy);
    assert_eq!(out.notes.len(), 1);
    assert_eq!(out.notes[0].midi, 52);
    assert_eq!(out.removed, 2);
    assert_eq!(out.octaves_raised, 0);
}

#[test]
fn hard_conserva_todos() {
    let dts = [det(0.0, 0.05, 48, 0.1), det(0.5, 0.2, 50, 0.2)];
    let out = simplify(&dts, Level::Hard);
    assert_eq!(out.notes.len(), 2);
    assert_eq!(out.removed, 0);
}

#[test]
fn easy_recorta_span() {
    // span 6 > 4: se quita la nota de midi más grave (48)
    let dts = [det(0.0, 0.2, 48, 0.9), det(0.5, 0.2, 54, 0.9)];
    let out = simplify(&dts, Level::Easy);
    assert_eq!(out.notes.len(), 1);
    assert_eq!(out.notes[0].midi, 54);
    assert_eq!(out.removed, 1);
}

#[test]
fn easy_recorta_iterativamente() {
    // span 7 > 4: se quita 48, queda span 3
    let dts = [
        det(0.0, 0.2, 48, 0.9),
        det(0.5, 0.2, 52, 0.9),
        det(1.0, 0.2, 55, 0.9),
    ];
    let out = simplify(&dts, Level::Easy);
    assert_eq!(out.notes.len(), 2);
    assert_eq!((out.notes[0].midi, out.notes[1].midi), (52, 55));
    assert_eq!(out.removed, 1);
}

#[test]
fn normal_acepta_span_5() {
    // span 5 <= 5: se conservan ambas
    let dts = [det(0.0, 0.2, 48, 0.9), det(0.5, 0.2, 53, 0.9)];
    let out = simplify(&dts, Level::Normal);
    assert_eq!(out.notes.len(), 2);
    let m = metric(&out);
    assert_eq!(m.span, 5);
    assert_eq!(m.max_jump, 5);
    assert_eq!(m.removed, 0);
    assert_eq!(m.octaves_raised, 0);
}

#[test]
fn subir_octava_si_traste_mayor_que_12() {
    // midi 60 -> traste 17 > 12 -> sube una octava (midi 72)
    let dts = [det(0.0, 0.2, 60, 0.9)];
    let out = simplify(&dts, Level::Hard);
    assert_eq!(out.notes.len(), 1);
    assert_eq!(out.notes[0].midi, 72);
    assert_eq!(out.octaves_raised, 1);
}

#[test]
fn metric_y_niveles() {
    // easy: span 4 (48..52), sin cortes ni octavas
    let dts = [det(0.0, 0.2, 48, 0.9), det(0.5, 0.2, 52, 0.9)];
    let out = simplify(&dts, Level::Easy);
    let m = metric(&out);
    assert_eq!((m.span, m.max_jump), (4, 4));
    assert_eq!((m.octaves_raised, m.removed), (0, 0));
    assert!(Level::Easy.allows(&m));
    assert!(Level::Normal.allows(&m));
    let bad = DifficultyMetric {
        span: 9,
        max_jump: 9,
        octaves_raised: 0,
        removed: 0,
    };
    assert!(!Level::Easy.allows(&bad));
    assert!(!Level::Normal.allows(&bad));
    assert!(Level::Hard.allows(&bad));
}
