//! Tests de propiedad para `src/fretting.rs`.
//!
//! Se incluye el módulo fuente con `#[path]` para poder compilarlo y testearlo
//! sin tocar `main.rs`.

#[path = "../src/fretting.rs"]
mod fretting;

use fretting::{Config, Note, Position, Tuning};

struct Lcg(u64);

impl Lcg {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u32(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }

    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        debug_assert!(hi >= lo);
        lo + (self.next_u32() % ((hi - lo + 1) as u32)) as i32
    }
}

fn note(start: f32, dur: f32, midi: i32) -> Note {
    Note { start, dur, midi }
}

/// Todo MIDI del rango E1..G4 tiene al menos una asignación válida.
#[test]
fn every_midi_28_to_67_has_valid_assignment() {
    let tunings = [Tuning::eadg(), Tuning::dadg(), Tuning::beadg()];
    for tuning in tunings {
        // 24 trastes: la cuerda G (43) + 24 = 67.
        let cfg = Config {
            max_fret: 24,
            ..Config::with_tuning(tuning.clone())
        };
        for midi in 28..=67 {
            assert!(!cfg.candidates(midi).is_empty(), "sin candidatos: {midi}");
            let notes = [note(0.0, 0.1, midi)];
            let pos = cfg.assign(&notes);
            assert_eq!(pos.len(), 1);
            assert!(
                cfg.is_valid(&notes, &pos),
                "asignación inválida: {midi} -> {:?}",
                pos[0]
            );
            assert_eq!(cfg.position_midi(pos[0]), midi);
        }
    }
}

/// EADG estándar (20 trastes) cubre E1..D#4 (28..63); los agudos que no llegan
/// se degradan sin pánico y sin salirse del mástil.
#[test]
fn out_of_range_stays_on_fretboard() {
    let cfg = Config::eadg();
    let notes = [note(0.0, 0.1, 67), note(0.2, 0.1, 20)];
    let pos = cfg.assign(&notes);
    assert_eq!(pos.len(), 2);
    for p in &pos {
        assert!(p.string < cfg.tuning.strings());
        assert!((0..=cfg.max_fret).contains(&p.fret), "{p:?}");
    }
}

/// Un acorde usa una cuerda distinta por nota y respeta las alturas.
#[test]
fn chords_use_distinct_strings() {
    let cfg = Config::eadg();
    let notes = [
        note(0.0, 0.25, 40),
        note(0.0, 0.25, 45),
        note(0.0, 0.25, 50),
    ];
    let pos = cfg.assign(&notes);
    assert_eq!(pos.len(), 3);
    assert!(cfg.is_valid(&notes, &pos));
    let mut strings: Vec<usize> = pos.iter().map(|p| p.string).collect();
    strings.sort_unstable();
    strings.dedup();
    assert_eq!(strings.len(), 3);
    for (n, p) in notes.iter().zip(&pos) {
        assert_eq!(cfg.position_midi(*p), n.midi);
    }
}

/// Doble cuerda: dos notas simultáneas.
#[test]
fn double_stops_assign_two_strings() {
    let cfg = Config::eadg();
    let notes = [note(0.0, 0.5, 33), note(0.0, 0.5, 38)];
    let pos = cfg.assign(&notes);
    assert!(cfg.is_valid(&notes, &pos));
    assert_ne!(pos[0].string, pos[1].string);
}

/// Tras una pausa > 1 s no se acumula penalización de salto grande.
#[test]
fn pause_relaxes_transition() {
    let cfg = Config::eadg();
    let near = [note(0.0, 0.25, 40), note(0.30, 0.25, 55)];
    let far = [note(0.0, 0.25, 40), note(2.00, 0.25, 55)];
    let (pn, cn) = cfg.solve(&near);
    let (pf, cf) = cfg.solve(&far);
    assert!(cfg.is_valid(&near, &pn));
    assert!(cfg.is_valid(&far, &pf));
    assert!(
        cf < cn,
        "pausa larga debería abaratar la transición: far={cf} near={cn}"
    );
}

/// Más beam nunca empeora el coste (beam pequeño es subconjunto).
#[test]
fn beam_is_monotone_in_cost() {
    let mut rng = Lcg::new(42);
    let mut notes = Vec::new();
    let mut t = 0.0f32;
    let mut midi = 40;
    for _ in 0..24 {
        midi = (midi + rng.range(-4, 4)).clamp(28, 63);
        notes.push(note(t, 0.15, midi));
        t += 0.2;
    }
    let small = Config {
        beam: 1,
        ..Config::eadg()
    };
    let big = Config {
        beam: 64,
        ..Config::eadg()
    };
    let (_, c_small) = small.solve(&notes);
    let (_, c_big) = big.solve(&notes);
    assert!(c_small.is_finite() && c_big.is_finite());
    assert!(c_big <= c_small + 1e-4, "big={c_big} small={c_small}");
}

/// Propiedad principal: en melodías con movimientos pequeños, los saltos
/// de más de 7 trastes son raros (< 5 %).
#[test]
fn large_fret_jumps_are_rare() {
    let cfg = Config {
        beam: 64,
        ..Config::eadg()
    };
    let mut rng = Lcg::new(2026);
    let mut jumps = 0usize;
    let mut transitions = 0usize;

    for _ in 0..200 {
        let mut notes = Vec::new();
        let mut t = 0.0f32;
        let mut midi = 40;
        for _ in 0..64 {
            // Paso pequeño la mayoría de las veces; salto ocasional.
            let step = if rng.range(0, 9) == 0 {
                rng.range(-9, 9)
            } else {
                rng.range(-3, 3)
            };
            midi = (midi + step).clamp(28, 63);
            notes.push(note(t, 0.12, midi));
            t += 0.15;
        }
        let pos = cfg.assign(&notes);
        assert!(cfg.is_valid(&notes, &pos));
        for w in pos.windows(2) {
            transitions += 1;
            if w[0].fret > 0 && w[1].fret > 0 && (w[0].fret - w[1].fret).abs() > 7 {
                jumps += 1;
            }
        }
    }

    let ratio = jumps as f64 / transitions as f64;
    assert!(
        ratio < 0.05,
        "saltos > 7 trastes demasiado frecuentes: {jumps}/{transitions} = {ratio:.4}"
    );
}

/// Afinaciones alternativas: drop D y 5 cuerdas alcanzan notas que EADG no.
#[test]
fn alternate_tunings_reach_low_notes() {
    let dadg = Config::dadg();
    let pos = dadg.assign(&[note(0.0, 0.1, 26)]);
    assert!(dadg.is_valid(&[note(0.0, 0.1, 26)], &pos));
    assert_eq!((pos[0].string, pos[0].fret), (0, 0));

    let beadg = Config::beadg();
    let pos = beadg.assign(&[note(0.0, 0.1, 24)]);
    assert!(beadg.is_valid(&[note(0.0, 0.1, 24)], &pos));
    assert_eq!((pos[0].string, pos[0].fret), (0, 1));
}

/// El render ASCII coloca acordes en la misma columna.
#[test]
fn ascii_tab_renders_chord() {
    let cfg = Config::eadg();
    let notes = [
        note(0.0, 0.25, 40),
        note(0.0, 0.25, 45),
        note(0.0, 0.25, 50),
    ];
    let pos = cfg.assign(&notes);
    let tab = cfg.ascii_tab(&notes, &pos, 8);
    assert_eq!(tab.lines().filter(|l| l.contains('|')).count(), 4);
    for p in &pos {
        assert!(
            tab.contains(&p.fret.to_string()),
            "falta el traste {} en\n{tab}",
            p.fret
        );
    }
}

/// Vacío y orden estable: no pánico y una posición por nota.
#[test]
fn empty_and_single_inputs() {
    let cfg = Config::eadg();
    assert!(cfg.assign(&[]).is_empty());
    let notes: Vec<Note> = (0..8).map(|i| note(i as f32 * 0.2, 0.1, 28 + i)).collect();
    let a: Vec<Position> = cfg.assign(&notes);
    let b: Vec<Position> = cfg.assign(&notes);
    assert_eq!(a, b);
    assert!(cfg.is_valid(&notes, &a));
}
