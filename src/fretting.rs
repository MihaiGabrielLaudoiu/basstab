//! Asignación cuerda/traste (fretting) mediante programación dinámica (beam search).
//!
//! Mejora el DP de `main.rs`:
//! - penalizaciones configurables (`Config`),
//! - beam search para limitar estados,
//! - acordes / dobles cuerdas (notas con el mismo `start`, cuerdas distintas),
//! - afinaciones EADG, DADG y 5 cuerdas (BEADG),
//! - relajación del salto tras pausas largas,
//! - fallback seguro para notas fuera de rango (no entra en pánico).
//!
//! La entrada son notas monofónicas o acordes (mismo `start`) y la salida es una
//! `Position` por nota, en el mismo orden de entrada.

/// Una nota detectada. Se define aquí para no depender del resto del crate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start: f32,
    pub dur: f32,
    pub midi: i32,
}

/// Posición de una nota: cuerda (0 = más grave) y traste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub string: usize,
    pub fret: i32,
}

/// Afinación: MIDI de cada cuerda al aire, de la más grave a la más aguda.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tuning {
    pub open: Vec<i32>,
}

impl Tuning {
    /// E1 A1 D2 G2 (bajo de 4 cuerdas estándar).
    pub fn eadg() -> Self {
        Self {
            open: vec![28, 33, 38, 43],
        }
    }

    /// D1 A1 D2 G2 (drop D).
    pub fn dadg() -> Self {
        Self {
            open: vec![26, 33, 38, 43],
        }
    }

    /// B0 E1 A1 D2 G2 (bajo de 5 cuerdas).
    pub fn beadg() -> Self {
        Self {
            open: vec![23, 28, 33, 38, 43],
        }
    }

    pub fn strings(&self) -> usize {
        self.open.len()
    }
}

/// Parámetros del DP. Construye con [`Config::eadg`] y ajusta campos.
#[derive(Clone, Debug)]
pub struct Config {
    pub tuning: Tuning,
    pub max_fret: i32,
    /// Coste lineal por traste (prefiere posiciones bajas).
    pub fret_weight: f32,
    /// Bonus a cuerdas al aire.
    pub open_bonus: f32,
    /// Coste por cambiar de cuerda entre notas.
    pub string_jump_weight: f32,
    /// Coste lineal por salto de traste.
    pub fret_jump_weight: f32,
    /// Salto de traste a partir del cual se penaliza de forma cuadrática.
    pub big_jump_threshold: f32,
    /// Peso de la penalización cuadrática del salto grande.
    pub big_jump_weight: f32,
    /// Pausa (s) a partir de la cual se relaja el coste de transición.
    pub gap_relax_after: f32,
    /// Factor de relajación aplicado tras una pausa larga.
    pub gap_relax_factor: f32,
    /// Estados conservados por capa del beam.
    pub beam: usize,
    /// Tolerancia (s) para agrupar notas como acorde.
    pub chord_tol: f32,
    /// Coste extra por cada nota adicional de un acorde.
    pub chord_penalty: f32,
    /// Máximo de combinaciones cuerda/traste consideradas por evento.
    pub max_candidates: usize,
}

impl Config {
    pub fn with_tuning(tuning: Tuning) -> Self {
        Self {
            tuning,
            max_fret: 20,
            fret_weight: 0.1,
            open_bonus: 0.3,
            string_jump_weight: 0.5,
            fret_jump_weight: 1.0,
            big_jump_threshold: 4.0,
            big_jump_weight: 1.0,
            gap_relax_after: 1.0,
            gap_relax_factor: 0.3,
            beam: 8,
            chord_tol: 0.02,
            chord_penalty: 0.05,
            max_candidates: 256,
        }
    }

    /// Configuración por defecto para EADG, 0-20 trastes.
    pub fn eadg() -> Self {
        Self::with_tuning(Tuning::eadg())
    }

    pub fn dadg() -> Self {
        Self::with_tuning(Tuning::dadg())
    }

    pub fn beadg() -> Self {
        Self::with_tuning(Tuning::beadg())
    }

    /// MIDI que produce una posición en esta afinación.
    pub fn position_midi(&self, p: Position) -> i32 {
        self.tuning.open[p.string] + p.fret
    }

    /// Candidatos (cuerda, traste) para un MIDI, de grave a agudo.
    pub fn candidates(&self, midi: i32) -> Vec<Position> {
        candidates(&self.tuning, self.max_fret, midi)
    }

    fn own_cost(&self, p: Position) -> f32 {
        self.fret_weight * p.fret as f32 - if p.fret == 0 { self.open_bonus } else { 0.0 }
    }

    fn pair_cost(&self, a: Position, b: Position) -> f32 {
        let jump = if a.fret > 0 && b.fret > 0 {
            (a.fret - b.fret).abs() as f32
        } else {
            0.0
        };
        let big = if jump > self.big_jump_threshold {
            self.big_jump_weight * (jump - self.big_jump_threshold).powi(2)
        } else {
            0.0
        };
        self.fret_jump_weight * jump
            + self.string_jump_weight * (a.string as f32 - b.string as f32).abs()
            + big
    }

    fn option_cost(&self, opt: &[Position]) -> f32 {
        opt.iter().map(|&p| self.own_cost(p)).sum::<f32>()
            + self.chord_penalty * opt.len().saturating_sub(1) as f32
    }

    fn transition(&self, prev: &[Position], cur: &[Position], relax: f32) -> f32 {
        let mut sum = 0.0;
        for &a in cur {
            let mut best = f32::MAX;
            for &b in prev {
                let c = self.pair_cost(a, b);
                if c < best {
                    best = c;
                }
            }
            sum += best;
        }
        relax * sum
    }

    fn clamp_position(&self, midi: i32) -> Position {
        let mut best = Position { string: 0, fret: 0 };
        let mut best_err = i32::MAX;
        for (s, &open) in self.tuning.open.iter().enumerate() {
            let fret = (midi - open).clamp(0, self.max_fret);
            let err = (midi - (open + fret)).abs();
            if err < best_err {
                best_err = err;
                best = Position { string: s, fret };
            }
        }
        best
    }

    /// Agrupa notas consecutivas con el mismo `start` (dentro de `chord_tol`).
    fn events(&self, notes: &[Note]) -> Vec<Event> {
        let mut events: Vec<Event> = Vec::new();
        for (i, n) in notes.iter().enumerate() {
            if let Some(last) = events.last_mut() {
                if (n.start - last.start).abs() <= self.chord_tol {
                    last.idx.push(i);
                    last.end = last.end.max(n.start + n.dur);
                    continue;
                }
            }
            events.push(Event {
                start: n.start,
                end: n.start + n.dur,
                idx: vec![i],
            });
        }
        events
    }

    /// Combinaciones de posiciones para un evento, con cuerdas distintas.
    fn event_options(&self, notes: &[Note], idx: &[usize]) -> Vec<Vec<Position>> {
        let cands: Vec<Vec<Position>> = idx
            .iter()
            .map(|&i| {
                let mut c = candidates(&self.tuning, self.max_fret, notes[i].midi);
                c.sort_by(|a, b| {
                    self.own_cost(*a)
                        .total_cmp(&self.own_cost(*b))
                        .then(a.string.cmp(&b.string))
                });
                if c.is_empty() {
                    c.push(self.clamp_position(notes[i].midi));
                }
                c
            })
            .collect();

        // Un acorde no puede tocar más cuerdas que las disponibles.
        if cands.len() > self.tuning.strings() || cands.len() > 8 {
            return vec![cands.iter().map(|c| c[0]).collect()];
        }

        let mut out: Vec<Vec<Position>> = Vec::new();
        let mut cur: Vec<Position> = Vec::with_capacity(cands.len());
        push_combinations(0, &cands, 0, &mut cur, &mut out, self.max_candidates.max(1));

        if out.is_empty() {
            // Sin combinación con cuerdas distintas: degradación segura.
            out.push(cands.iter().map(|c| c[0]).collect());
        }
        out
    }

    /// Asigna cuerda/traste a cada nota (mismo orden que `notes`).
    pub fn assign(&self, notes: &[Note]) -> Vec<Position> {
        self.solve(notes).0
    }

    /// Como [`Config::assign`] pero devuelve también el coste total del DP.
    pub fn solve(&self, notes: &[Note]) -> (Vec<Position>, f32) {
        if notes.is_empty() {
            return (Vec::new(), 0.0);
        }
        let events = self.events(notes);
        let beam = self.beam.max(1);
        let mut layers: Vec<Layer> = Vec::with_capacity(events.len());

        let mut first: Vec<(Vec<Position>, f32)> = self
            .event_options(notes, &events[0].idx)
            .into_iter()
            .map(|opt| {
                let c = self.option_cost(&opt);
                (opt, c)
            })
            .collect();
        first.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0[0].string.cmp(&b.0[0].string)));
        first.truncate(beam);
        layers.push(Layer {
            assignments: first.iter().map(|s| s.0.clone()).collect(),
            costs: first.iter().map(|s| s.1).collect(),
            back: vec![0; first.len()],
        });

        for i in 1..events.len() {
            let gap = events[i].start - events[i - 1].end;
            let relax = if gap > self.gap_relax_after {
                self.gap_relax_factor
            } else {
                1.0
            };
            let prev = &layers[i - 1];
            let mut next: Vec<(Vec<Position>, f32, usize)> = Vec::new();
            for opt in self.event_options(notes, &events[i].idx) {
                let own = self.option_cost(&opt);
                let mut best = (f32::MAX, 0usize);
                for (j, prev_opt) in prev.assignments.iter().enumerate() {
                    let t = prev.costs[j] + self.transition(prev_opt, &opt, relax);
                    if t < best.0 {
                        best = (t, j);
                    }
                }
                next.push((opt, best.0 + own, best.1));
            }
            next.sort_by(|a, b| a.1.total_cmp(&b.1));
            next.truncate(beam);
            layers.push(Layer {
                assignments: next.iter().map(|s| s.0.clone()).collect(),
                costs: next.iter().map(|s| s.1).collect(),
                back: next.iter().map(|s| s.2).collect(),
            });
        }

        let last = layers.len() - 1;
        let mut k = (0..layers[last].costs.len())
            .min_by(|&a, &b| layers[last].costs[a].total_cmp(&layers[last].costs[b]))
            .expect("al menos un estado por capa");
        let mut picked = vec![0usize; layers.len()];
        picked[last] = k;
        for i in (1..layers.len()).rev() {
            k = layers[i].back[k];
            picked[i - 1] = k;
        }

        let mut positions = vec![Position { string: 0, fret: 0 }; notes.len()];
        for (i, ev) in events.iter().enumerate() {
            let assignment = &layers[i].assignments[picked[i]];
            for (j, &ni) in ev.idx.iter().enumerate() {
                positions[ni] = assignment[j];
            }
        }
        (positions, layers[last].costs[picked[last]])
    }

    /// Comprueba que la asignación respeta rango, cuerdas y alturas.
    pub fn is_valid(&self, notes: &[Note], positions: &[Position]) -> bool {
        if notes.len() != positions.len() {
            return false;
        }
        for ev in self.events(notes) {
            let mut seen = 0u64;
            for &i in &ev.idx {
                let p = positions[i];
                if p.string >= self.tuning.strings() || p.fret < 0 || p.fret > self.max_fret {
                    return false;
                }
                if self.position_midi(p) != notes[i].midi {
                    return false;
                }
                let bit = 1u64 << p.string;
                if seen & bit != 0 {
                    return false;
                }
                seen |= bit;
            }
        }
        true
    }

    /// Render ASCII sencillo (cuerda más aguda arriba). Los acordes comparten columna.
    pub fn ascii_tab(&self, notes: &[Note], positions: &[Position], per_line: usize) -> String {
        if notes.len() != positions.len() || notes.is_empty() {
            return String::new();
        }
        let strings = self.tuning.strings();
        let events = self.events(notes);
        let mut out = String::new();
        for chunk in events.chunks(per_line.max(1)) {
            let mut rows = vec![String::new(); strings];
            for ev in chunk {
                let mut width = 1;
                let mut per_string = vec![None; strings];
                for &ni in &ev.idx {
                    let p = positions[ni];
                    if p.string < strings {
                        per_string[p.string] = Some(p.fret);
                        width = width.max(p.fret.to_string().len());
                    }
                }
                for (s, row) in rows.iter_mut().enumerate() {
                    match per_string[s] {
                        Some(f) => {
                            let t = f.to_string();
                            row.push_str(&t);
                            row.push_str(&"-".repeat(width - t.len()));
                        }
                        None => row.push_str(&"-".repeat(width)),
                    }
                    row.push('-');
                }
            }
            for s in (0..strings).rev() {
                out.push_str(&format!(
                    "{:>2}|{}|\n",
                    pitch_class(self.tuning.open[s]),
                    rows[s]
                ));
            }
            out.push('\n');
        }
        out
    }
}

#[derive(Clone, Debug)]
struct Event {
    start: f32,
    end: f32,
    idx: Vec<usize>,
}

#[derive(Clone, Debug)]
struct Layer {
    assignments: Vec<Vec<Position>>,
    costs: Vec<f32>,
    back: Vec<usize>,
}

fn candidates(tuning: &Tuning, max_fret: i32, midi: i32) -> Vec<Position> {
    tuning
        .open
        .iter()
        .enumerate()
        .filter_map(|(string, &open)| {
            let fret = midi - open;
            (0..=max_fret)
                .contains(&fret)
                .then_some(Position { string, fret })
        })
        .collect()
}

fn push_combinations(
    k: usize,
    cands: &[Vec<Position>],
    used: u64,
    cur: &mut Vec<Position>,
    out: &mut Vec<Vec<Position>>,
    cap: usize,
) {
    if out.len() >= cap {
        return;
    }
    if k == cands.len() {
        out.push(cur.clone());
        return;
    }
    for p in &cands[k] {
        let bit = 1u64 << p.string;
        if used & bit != 0 {
            continue;
        }
        cur.push(*p);
        push_combinations(k + 1, cands, used | bit, cur, out, cap);
        cur.pop();
        if out.len() >= cap {
            return;
        }
    }
}

/// Nombre de clase de altura (sin octava) para etiquetas de cuerda.
pub fn pitch_class(midi: i32) -> &'static str {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    NAMES[midi.rem_euclid(12) as usize]
}
