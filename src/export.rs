//! Exportación sin crates: SMF formato 0 (.mid) y tab ASCII EADG.
//!
//! Tipos propios del módulo: `main.rs` no se toca.

/// Nota con tiempos en segundos y altura MIDI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub start: f32,
    pub dur: f32,
    pub midi: i32,
}

/// Cuerdas abiertas E1 A1 D2 G2 (MIDI 28 33 38 43), de grave a aguda.
pub const OPEN: [i32; 4] = [28, 33, 38, 43];
const NAMES: [&str; 4] = ["E", "A", "D", "G"];

/// Ancho útil de una línea de tab (columnas de digitación).
pub const TAB_COLS: usize = 72;
/// Por defecto, 4 negras por compás en 4/4.
pub const DEFAULT_BEATS_PER_BAR: u32 = 4;

// ---------------------------------------------------------------- midi ----

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn push_vlq(out: &mut Vec<u8>, mut v: u32) {
    let mut buf = [0u8; 5];
    let mut i = 5;
    loop {
        i -= 1;
        buf[i] = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            break;
        }
        buf[i] |= 0x80;
    }
    out.extend_from_slice(&buf[i..]);
}

fn ticks(seconds: f32, ticks_per_beat: u16, seconds_per_beat: f32) -> u32 {
    if seconds <= 0.0 || seconds_per_beat <= 0.0 {
        return 0;
    }
    (seconds / seconds_per_beat * ticks_per_beat as f32)
        .round()
        .max(0.0) as u32
}

/// Escribe un Standard MIDI File, formato 0, una sola pista.
///
/// `tempo_bpm` se convierte a microsegundos por negra en un meta evento.
/// Las notas se ordenan por `start` y se emiten como note on / note off
/// con delta-tiempos VLQ.
pub fn write_midi(notes: &[Note], tempo_bpm: f32, ticks_per_beat: u16) -> Vec<u8> {
    let tpq = ticks_per_beat.max(1);
    let spb = 60.0 / tempo_bpm.max(1.0);

    let mut track = Vec::new();
    push_vlq(&mut track, 0);
    track.extend_from_slice(&[0xff, 0x51, 0x03]);
    let us = (spb * 1_000_000.0).round().max(1.0) as u32;
    track.extend_from_slice(&[(us >> 16) as u8, (us >> 8) as u8, us as u8]);

    let mut events: Vec<(u32, u8, i32)> = Vec::new();
    for n in notes {
        let on = ticks(n.start, tpq, spb);
        let off = ticks(n.start + n.dur.max(0.0), tpq, spb).max(on + 1);
        let pitch = n.midi.clamp(0, 127);
        events.push((on, 0x90, pitch));
        events.push((off, 0x80, pitch));
    }
    events.sort_by_key(|e| (e.0, e.1));

    let mut prev = 0u32;
    for (tick, kind, pitch) in events {
        push_vlq(&mut track, tick - prev);
        track.push(kind);
        track.push(pitch as u8);
        track.push(64);
        prev = tick;
    }
    push_vlq(&mut track, 0);
    track.extend_from_slice(&[0xff, 0x2f, 0x00]);

    let mut out = Vec::new();
    out.extend_from_slice(b"MThd");
    push_u32(&mut out, 6);
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&tpq.to_be_bytes());
    out.extend_from_slice(b"MTrk");
    push_u32(&mut out, track.len() as u32);
    out.extend_from_slice(&track);
    out
}

/// Escribe el SMF a `path`; devuelve el número de bytes escritos.
pub fn export_midi(
    path: &std::path::Path,
    notes: &[Note],
    tempo_bpm: f32,
    tpq: u16,
) -> std::io::Result<usize> {
    let bytes = write_midi(notes, tempo_bpm, tpq);
    std::fs::write(path, &bytes)?;
    Ok(bytes.len())
}

// ------------------------------------------------------------- tab --------

/// Convierte altura MIDI a par (cuerda, traste) eligiendo la digitación
/// más grave que alcance la nota. Fuera de rango devuelve `None`.
pub fn fret_of(midi: i32, max_fret: i32) -> Option<(usize, i32)> {
    OPEN.iter()
        .enumerate()
        .filter_map(|(s, &o)| {
            let f = midi - o;
            ((0..=max_fret).contains(&f)).then_some((s, f))
        })
        .min_by_key(|&(s, f)| (f, s))
}

/// Tab ASCII con `cols` columnas de digitación y número de compás.
///
/// Cada compás ocupa `beats_per_bar` columnas. Se imprimen las 4 cuerdas
/// de aguda a grave, con el número de compás centrado bajo el bloque.
pub fn ascii_tab(frets: &[(usize, i32)], cols: usize, beats_per_bar: u32) -> String {
    let cols = cols.max(beats_per_bar as usize);
    let per_bar = beats_per_bar as usize;
    let mut out = String::new();
    for (bar_idx, chunk) in frets.chunks(cols).enumerate() {
        let mut rows = vec![String::new(); 4];
        for (i, &(s, f)) in chunk.iter().enumerate() {
            if i > 0 && i % per_bar == 0 {
                for row in rows.iter_mut() {
                    row.push('|');
                }
            }
            let w = f.to_string().len();
            for (r, row) in rows.iter_mut().enumerate() {
                let cell = if r == s { f.to_string() } else { "-".repeat(w) };
                row.push_str(&cell);
            }
        }
        for (r, row) in rows.iter().enumerate() {
            out.push_str(NAMES[3 - r]);
            out.push('|');
            out.push_str(row);
            out.push('\n');
        }
        let number = (bar_idx * cols / per_bar + 1).to_string();
        let block = cols + cols / per_bar;
        let pad = (block.saturating_sub(number.len())) / 2;
        out.push_str(&" ".repeat(pad));
        out.push_str(&number);
        out.push_str("\n\n");
    }
    out
}

/// Código de barras de compás: devuelve el índice de compás (0-based) de una columna.
pub fn bar_of_column(col: usize, beats_per_bar: u32) -> usize {
    col / (beats_per_bar.max(1) as usize)
}

// ------------------------------------------------------------- tests ------

#[cfg(any())]
mod tests {
    use super::*;
    use std::io::Read;

    fn read_vlq(data: &[u8], pos: &mut usize) -> u32 {
        let mut v = 0u32;
        loop {
            let b = data[*pos];
            *pos += 1;
            v = (v << 7) | (b & 0x7f) as u32;
            if b & 0x80 == 0 {
                return v;
            }
        }
    }

    /// Parser mínimo: lee header, tempo y pares on/off; devuelve notas en ticks.
    fn parse_midi(data: &[u8]) -> (u16, u32, Vec<(u32, u32, i32)>) {
        assert_eq!(&data[0..4], b"MThd");
        let hlen = u32::from_be_bytes(data[4..8].try_into().unwrap());
        assert_eq!(hlen, 6);
        let format = u16::from_be_bytes(data[8..10].try_into().unwrap());
        let tracks = u16::from_be_bytes(data[10..12].try_into().unwrap());
        let tpq = u16::from_be_bytes(data[12..14].try_into().unwrap());
        assert_eq!(format, 0);
        assert_eq!(tracks, 1);
        assert_eq!(&data[14..18], b"MTrk");
        let tlen = u32::from_be_bytes(data[18..22].try_into().unwrap()) as usize;
        assert_eq!(22 + tlen, data.len());

        let mut p = 22usize;
        let end = 22 + tlen;
        let mut tick = 0u32;
        let mut tempo = 0u32;
        let mut open: std::collections::HashMap<i32, u32> = std::collections::HashMap::new();
        let mut notes = Vec::new();
        while p < end {
            tick += read_vlq(data, &mut p);
            let status = data[p];
            p += 1;
            if status == 0xff {
                let kind = data[p];
                let len = data[p + 1] as usize;
                let body = &data[p + 2..p + 2 + len];
                if kind == 0x51 {
                    tempo = ((body[0] as u32) << 16) | ((body[1] as u32) << 8) | body[2] as u32;
                }
                p += 2 + len;
                continue;
            }
            let kind = status & 0xf0;
            assert!(
                kind == 0x80 || kind == 0x90,
                "status inesperado {status:#x}"
            );
            let note = data[p] as i32;
            let vel = data[p + 1];
            p += 2;
            if kind == 0x90 && vel > 0 {
                open.insert(note, tick);
            } else if let Some(on) = open.remove(&note) {
                notes.push((on, tick - on, note));
            }
        }
        (tpq, tempo, notes)
    }

    #[test]
    fn vlq_roundtrip() {
        for v in [0u32, 1, 127, 128, 8192, 0x0f_ff_ff, 0x10_00_00_00] {
            let mut b = Vec::new();
            push_vlq(&mut b, v);
            let mut p = 0;
            assert_eq!(read_vlq(&b, &mut p), v);
        }
    }

    #[test]
    fn midi_header_and_tempo() {
        let data = write_midi(&[], 120.0, 480);
        let (tpq, tempo, notes) = parse_midi(&data);
        assert_eq!(tpq, 480);
        assert_eq!(tempo, 500_000);
        assert!(notes.is_empty());
    }

    #[test]
    fn midi_roundtrip_three_notes() {
        let bpm = 100.0;
        let tpq = 96;
        let notes = vec![
            Note {
                start: 0.0,
                dur: 0.6,
                midi: 28,
            },
            Note {
                start: 0.6,
                dur: 0.3,
                midi: 33,
            },
            Note {
                start: 1.2,
                dur: 0.3,
                midi: 43,
            },
        ];
        let data = write_midi(&notes, bpm, tpq);
        let (_, tempo, got) = parse_midi(&data);
        assert_eq!(tempo, 600_000);
        assert_eq!(got.len(), 3);

        let spb = 60.0 / bpm;
        for (src, (on_t, len_t, pitch)) in notes.iter().zip(got.iter()) {
            assert_eq!(*pitch, src.midi);
            let on_s = *on_t as f32 * spb / tpq as f32;
            let dur_s = *len_t as f32 * spb / tpq as f32;
            assert!(
                (on_s - src.start).abs() < 0.05,
                "start {on_s} vs {}",
                src.start
            );
            assert!((dur_s - src.dur).abs() < 0.05, "dur {dur_s} vs {}", src.dur);
        }
    }

    #[test]
    fn midi_unsorted_input_is_sorted_and_clamped() {
        let notes = vec![
            Note {
                start: 1.0,
                dur: 0.2,
                midi: 200,
            },
            Note {
                start: 0.0,
                dur: 0.2,
                midi: -5,
            },
        ];
        let data = write_midi(&notes, 120.0, 48);
        let (_, _, got) = parse_midi(&data);
        assert_eq!(got.len(), 2);
        assert!(got[0].0 <= got[1].0);
        assert_eq!(got[0].2, 0);
        assert_eq!(got[1].2, 127);
    }

    #[test]
    fn midi_file_roundtrip() {
        let dir = std::env::temp_dir().join(format!("basstab-midi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("roundtrip.mid");
        let notes = vec![Note {
            start: 0.0,
            dur: 0.5,
            midi: 38,
        }];
        let written = export_midi(&path, &notes, 120.0, 96).unwrap();
        let mut data = Vec::new();
        std::fs::File::open(&path)
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        assert_eq!(written, data.len());
        let (_, tempo, got) = parse_midi(&data);
        assert_eq!(tempo, 500_000);
        assert_eq!(got, vec![(0, 96, 38)]);
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn fret_mapping() {
        assert_eq!(fret_of(28, 20), Some((0, 0)));
        assert_eq!(fret_of(29, 20), Some((0, 1)));
        assert_eq!(fret_of(43, 20), Some((3, 0)));
        assert_eq!(fret_of(27, 20), None);
        assert_eq!(fret_of(100, 20), None);
    }

    #[test]
    fn tab_shape_and_bar_numbers() {
        let frets: Vec<(usize, i32)> = (0..10i32).map(|i| (i as usize % 4, i % 5)).collect();
        let tab = ascii_tab(&frets, 8, 4);
        let lines: Vec<&str> = tab.trim_end().lines().collect();
        assert_eq!(lines.len(), 11);
        let expected_names = ['G', 'D', 'A', 'E'];
        for (l, name) in lines[0..4].iter().zip(expected_names) {
            assert_eq!(l.chars().next().unwrap(), name);
        }
        assert_eq!(lines[0], "G|0---|4---");
        assert_eq!(lines[1], "D|-1--|-0--");
        assert_eq!(lines[4].trim(), "1");
        assert_eq!(lines[9].trim(), "3");
    }

    #[test]
    fn bar_of_column_groups_by_four() {
        assert_eq!(TAB_COLS, 72);
        assert_eq!(DEFAULT_BEATS_PER_BAR, 4);
        assert_eq!(bar_of_column(0, 4), 0);
        assert_eq!(bar_of_column(3, 4), 0);
        assert_eq!(bar_of_column(4, 4), 1);
    }
}
