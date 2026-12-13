//! Exportador AlphaTex.
//!
//! Convierte las notas del pipeline (`start`, `dur`, `midi`, `string`, `fret`)
//! en texto AlphaTex válido para alphaTab: afinación de bajo `(G2 D2 A1 E1)`,
//! compás 4/4 y cuantización a semicorcheas (16avos).
//!
//! Convención de `string`: índice 0..=3 donde **0 = cuerda más grave (E1)**,
//! igual que el resto del crate. En AlphaTex la cuerda 1 es la más aguda (G2),
//! así que la conversión es `4 - string`.
#![allow(dead_code)]

use std::fmt::Write as _;

/// Nota transcrita: (inicio en s, duración en s, MIDI, cuerda 0..=3, traste).
pub type TabNote = (f32, f32, i32, usize, i32);

/// Semicorcheas por compás en 4/4.
const SLOTS_PER_BAR: i64 = 16;
/// Número de cuerdas del bajo.
const NUM_STRINGS: usize = 4;

#[derive(Clone)]
struct Group {
    start: i64,
    len: i64,
    /// (cuerda AlphaTex 1..=4, traste)
    notes: Vec<(usize, i32)>,
}

#[derive(Clone)]
enum Kind {
    Note(Vec<(usize, i32)>),
    Tie(Vec<(usize, i32)>),
    Rest,
}

#[derive(Clone)]
struct Item {
    start: i64,
    len: i64,
    kind: Kind,
}

/// Genera el texto AlphaTex a partir de las notas y el BPM.
pub fn to_alphatex(notes: &[TabNote], bpm: f32) -> String {
    let bpm = if bpm.is_finite() && bpm > 0.0 {
        bpm
    } else {
        120.0
    };
    let sec_per_slot = 60.0 / bpm / 4.0;

    let mut groups = build_groups(notes, sec_per_slot);
    clamp_overlaps(&mut groups);
    let items = split_at_bars(&groups);

    let end_slot = items.iter().map(|it| it.start + it.len).max().unwrap_or(0);
    let bars = ((end_slot + SLOTS_PER_BAR - 1) / SLOTS_PER_BAR).max(1);

    let mut body = String::new();
    for bar in 0..bars {
        let bar_start = bar * SLOTS_PER_BAR;
        let bar_end = bar_start + SLOTS_PER_BAR;
        let mut measure = String::new();
        let mut cursor = bar_start;

        while cursor < bar_end {
            let item = items
                .iter()
                .find(|it| it.start == cursor && it.start < bar_end);
            if let Some(it) = item {
                emit_item(&mut measure, it);
                cursor = (it.start + it.len).min(bar_end);
            } else {
                let next = items
                    .iter()
                    .map(|it| it.start)
                    .filter(|&s| s > cursor && s < bar_end)
                    .min()
                    .unwrap_or(bar_end);
                emit_rests(&mut measure, next - cursor);
                cursor = next;
            }
        }

        let _ = writeln!(body, "{}|", measure.trim_end());
    }

    let mut out = String::new();
    let _ = writeln!(out, "\\tempo {}", fmt_bpm(bpm));
    out.push_str("\\track \"Bass\"\n");
    out.push_str("\\staff {tabs}\n");
    out.push_str("\\tuning (G2 D2 A1 E1)\n");
    out.push_str("\\ts 4 4\n");
    out.push_str(&body);
    out
}

fn fmt_bpm(bpm: f32) -> String {
    if (bpm.round() - bpm).abs() < 0.01 {
        format!("{}", bpm.round() as i64)
    } else {
        format!("{:.2}", bpm)
    }
}

fn build_groups(notes: &[TabNote], sec_per_slot: f32) -> Vec<Group> {
    let mut flat: Vec<(i64, i64, (usize, i32))> = notes
        .iter()
        .filter_map(|&(start, dur, _midi, string, fret)| {
            if string >= NUM_STRINGS || fret < 0 {
                return None;
            }
            let q_start = if start.is_finite() {
                (start / sec_per_slot).round().max(0.0) as i64
            } else {
                0
            };
            let q_len = if dur.is_finite() {
                (dur / sec_per_slot).round().max(1.0) as i64
            } else {
                1
            };
            Some((q_start, q_len, (NUM_STRINGS - string, fret)))
        })
        .collect();

    // orden estable por inicio y, dentro del mismo inicio, por cuerda
    flat.sort_by_key(|&(start, _, (string, _))| (start, string));

    let mut groups: Vec<Group> = Vec::new();
    for (start, len, note) in flat {
        if let Some(g) = groups.last_mut() {
            if g.start == start {
                g.len = g.len.max(len);
                if !g.notes.iter().any(|n| n.0 == note.0) {
                    g.notes.push(note);
                }
                continue;
            }
        }
        groups.push(Group {
            start,
            len,
            notes: vec![note],
        });
    }
    groups
}

/// Evita solapes: una nota no puede durar más que el hueco hasta la siguiente.
fn clamp_overlaps(groups: &mut [Group]) {
    for i in 0..groups.len() {
        if i + 1 < groups.len() {
            let next = groups[i + 1].start;
            let end = groups[i].start + groups[i].len;
            if next > groups[i].start && end > next {
                groups[i].len = next - groups[i].start;
            }
        }
    }
}

/// Divide cada grupo en tramos que no cruzan el compás. El primer tramo es la
/// nota y los siguientes son ligaduras (tie).
fn split_at_bars(groups: &[Group]) -> Vec<Item> {
    let mut items = Vec::new();
    for g in groups {
        let mut pos = g.start;
        let mut first = true;
        while pos < g.start + g.len {
            let bar_end = ((pos / SLOTS_PER_BAR) + 1) * SLOTS_PER_BAR;
            let seg_end = bar_end.min(g.start + g.len);
            let len = seg_end - pos;
            let kind = if first {
                Kind::Note(g.notes.clone())
            } else {
                Kind::Tie(g.notes.clone())
            };
            items.push(Item {
                start: pos,
                len,
                kind,
            });
            first = false;
            pos = seg_end;
        }
    }
    items.sort_by_key(|it| it.start);
    items
}

/// Descompone un número de semicorcheas en potencias de dos (1,2,4,8,16).
fn decompose(mut n: i64) -> Vec<i64> {
    let mut parts = Vec::new();
    while n > 0 {
        let mut p = SLOTS_PER_BAR;
        while p > n {
            p /= 2;
        }
        parts.push(p);
        n -= p;
    }
    parts
}

/// Valor de duración AlphaTex para un tramo de `slots` semicorcheas.
fn dur_token(slots: i64) -> i64 {
    SLOTS_PER_BAR / slots
}

fn emit_item(out: &mut String, item: &Item) {
    let mut first = true;
    for slots in decompose(item.len) {
        let d = dur_token(slots);
        match &item.kind {
            Kind::Note(notes) => {
                if first {
                    let _ = write!(out, ":{} {} ", d, note_body(notes, false));
                } else {
                    let _ = write!(out, ":{} {} ", d, note_body(notes, true));
                }
            }
            Kind::Tie(notes) => {
                let _ = write!(out, ":{} {} ", d, note_body(notes, true));
            }
            Kind::Rest => {
                let _ = write!(out, ":{} r ", d);
            }
        }
        first = false;
    }
}

fn emit_rests(out: &mut String, slots: i64) {
    for part in decompose(slots) {
        let _ = write!(out, ":{} r ", dur_token(part));
    }
}

fn note_body(notes: &[(usize, i32)], tie: bool) -> String {
    let mut parts: Vec<String> = notes
        .iter()
        .map(|&(string, fret)| {
            if tie {
                format!("-.{}", string)
            } else {
                format!("{}.{}", fret, string)
            }
        })
        .collect();
    parts.sort();
    if parts.len() == 1 {
        parts.remove(0)
    } else {
        format!("({})", parts.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_balanced(tex: &str) -> bool {
        tex.matches('|').count() >= 1
    }

    #[test]
    fn header_has_tuning_and_time_signature() {
        let tex = to_alphatex(&[], 120.0);
        assert!(tex.contains("\\tuning (G2 D2 A1 E1)"));
        assert!(tex.contains("\\ts 4 4"));
        assert!(tex.contains("\\tempo 120"));
        // un compás de silencio
        assert!(tex.contains(":1 r"));
        assert!(is_balanced(&tex));
    }

    #[test]
    fn single_note_maps_string_and_quantizes() {
        // 0.5 s a 120 BPM = 4 semicorcheas (negra).
        let tex = to_alphatex(&[(0.0, 0.5, 45, 0, 3)], 120.0);
        // cuerda 0 (E1) -> cuerda AlphaTex 4
        assert!(tex.contains(":4 3.4"), "salida: {tex}");
        // resto del compás relleno con silencios
        assert!(tex.contains("r"));
    }

    #[test]
    fn quantization_rounds_to_sixteenths() {
        // 0.13 s ~ 1.04 semicorcheas -> 1
        let tex = to_alphatex(&[(0.13, 0.13, 40, 1, 0)], 120.0);
        assert!(tex.contains(":16 0.3"), "salida: {tex}");
    }

    #[test]
    fn simultaneous_notes_become_chord() {
        let tex = to_alphatex(&[(0.0, 0.25, 45, 0, 3), (0.0, 0.25, 50, 1, 3)], 120.0);
        assert!(tex.contains("(3.3 3.4)"), "salida: {tex}");
    }

    #[test]
    fn long_note_splits_across_bars_with_ties() {
        // 2.5 s a 120 BPM = 20 semicorcheas -> cruza el compás.
        let tex = to_alphatex(&[(0.0, 2.5, 40, 0, 0)], 120.0);
        let bars = tex.matches('|').count();
        assert!(bars >= 2, "salida: {tex}");
        assert!(tex.contains("-."), "falta ligadura: {tex}");
    }

    #[test]
    fn rests_fill_gaps() {
        // nota en la semicorchea 8 -> debe haber silencio antes.
        let tex = to_alphatex(&[(1.0, 0.125, 40, 0, 0)], 120.0);
        assert!(tex.contains(":8 r"), "salida: {tex}");
        assert!(tex.contains(":16 0.4"), "salida: {tex}");
    }

    #[test]
    fn invalid_bpm_falls_back() {
        let tex = to_alphatex(&[], 0.0);
        assert!(tex.contains("\\tempo 120"));
    }

    #[test]
    fn invalid_string_is_ignored() {
        let tex = to_alphatex(&[(0.0, 0.25, 40, 9, 0)], 120.0);
        // sin notas válidas -> compás de silencio
        assert!(tex.contains(":1 r"));
    }
}
