//! Tests de `src/eval.rs`. El modulo aun no esta declarado en main.rs
//! (tarea de fusion separada), asi que se incluye por path.
#[path = "../src/eval.rs"]
mod eval;

use eval::{evaluate, parse_ground_truth, EvalNote};

fn n(start_s: f64, midi: i32) -> EvalNote {
    EvalNote::new(start_s, midi)
}

#[test]
fn f1_perfecto_es_1() {
    let reference = [n(0.5, 33), n(1.0, 36), n(1.5, 33)];
    // Estimadas desordenadas y con onset corrido dentro de +-50 ms.
    let estimated = [n(1.48, 33), n(0.52, 33), n(1.0, 36)];
    let r = evaluate(&estimated, &reference);
    assert_eq!((r.tp, r.fp, r.fn_), (3, 0, 0));
    assert_eq!(r.f1, 1.0);
}

#[test]
fn f1_sin_aciertos_es_0() {
    let reference = [n(0.5, 33), n(1.0, 36)];
    // Pitch distinto en uno, onset fuera de tolerancia en otro.
    let estimated = [n(0.5, 34), n(1.20, 36)];
    let r = evaluate(&estimated, &reference);
    assert_eq!((r.tp, r.fp, r.fn_), (0, 2, 2));
    assert_eq!(r.f1, 0.0);
}

#[test]
fn f1_mitad_es_05() {
    let reference = [n(0.5, 33), n(1.0, 36)];
    let estimated = [n(0.5, 33), n(1.0, 40)];
    let r = evaluate(&estimated, &reference);
    assert_eq!((r.tp, r.fp, r.fn_), (1, 1, 1));
    assert_eq!(r.precision, 0.5);
    assert_eq!(r.recall, 0.5);
    assert_eq!(r.f1, 0.5);
}

#[test]
fn tolerancia_onset_50ms() {
    let reference = [n(1.0, 33)];
    assert_eq!(evaluate(&[n(1.05, 33)], &reference).f1, 1.0);
    assert_eq!(evaluate(&[n(1.051, 33)], &reference).f1, 0.0);
}

#[test]
fn emparejamiento_uno_a_uno() {
    // Dos estimadas gemelas para una sola referencia: solo un TP.
    let r = evaluate(&[n(0.5, 33), n(0.51, 33)], &[n(0.5, 33)]);
    assert_eq!((r.tp, r.fp, r.fn_), (1, 1, 0));
    assert_eq!(r.f1, 2.0 / 3.0);
}

#[test]
fn listas_vacias() {
    assert_eq!(evaluate(&[], &[]).f1, 1.0);
    assert_eq!(evaluate(&[], &[n(0.0, 33)]).f1, 0.0);
    assert_eq!(evaluate(&[n(0.0, 33)], &[]).f1, 0.0);
}

#[test]
fn acierto_cuerda_traste() {
    let reference = [
        EvalNote::with_tab(0.5, 38, 2, 0),
        EvalNote::with_tab(1.0, 40, 2, 2),
    ];
    // Pitch correcto en ambas; la segunda asigna otra cuerda/traste.
    let estimated = [
        EvalNote::with_tab(0.5, 38, 2, 0),
        EvalNote::with_tab(1.0, 40, 1, 7),
    ];
    let r = evaluate(&estimated, &reference);
    assert_eq!(r.f1, 1.0);
    assert_eq!((r.tab_correct, r.tab_total), (1, 2));
    assert_eq!(r.tab_accuracy, 0.5);
}

#[test]
fn parsea_fixture_another_one() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/eval_sample.json"
    );
    let json = std::fs::read_to_string(path).unwrap();
    let gt = parse_ground_truth(&json).unwrap();
    assert_eq!(gt.len(), 6);
    assert_eq!(gt[0], EvalNote::with_tab(0.5, 33, 1, 0));
    assert_eq!(gt[5], EvalNote::with_tab(1.75, 40, 2, 2));
    // Evaluar el propio ground truth debe dar F1 y tab perfectos.
    let r = evaluate(&gt, &gt);
    assert_eq!(r.f1, 1.0);
    assert_eq!(r.tab_accuracy, 1.0);
}

#[test]
fn parse_error_si_faltan_campos() {
    let bad = "{\"notes\": [{\"start\": 0.5, \"midi\": 33}]}";
    assert!(parse_ground_truth(bad).is_err());
}
