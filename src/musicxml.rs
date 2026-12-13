//! Exportador MusicXML 4.0 para tablatura de bajo (4 cuerdas EADG).
//! Genera partwise con <technical><string/><fret/></technical>, afinación,
//! compases y duraciones.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub start: f32,
    pub dur: f32,
    pub midi: i32,
}

const STRINGS: [(u8, &str, i8, i32); 4] = [
    (1, "G", 2, 43), // aguda
    (2, "D", 2, 38),
    (3, "A", 1, 33),
    (4, "E", 1, 28), // grave
];

// Afinación por línea de tablatura (línea 1 = cuerda más aguda = G2)
const TUNING: [(&str, i8, i8); 4] = [("G", 0, 2), ("D", 0, 2), ("A", 0, 1), ("E", 0, 1)];

const MAX_FRET: i32 = 24;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Placement {
    string: u8, // 1=G (aguda) .. 4=E (grave)
    fret: i32,
}

fn choose_placement(midi: i32, prev: Option<Placement>) -> Option<Placement> {
    let mut best: Option<(f32, Placement)> = None;
    for &(string, _, _, open) in &STRINGS {
        let fret = midi - open;
        if !(0..=MAX_FRET).contains(&fret) {
            continue;
        }
        let mut cost = fret as f32 * 0.1;
        if fret == 0 {
            cost -= 0.3;
        }
        if let Some(p) = prev {
            let jump = if fret > 0 && p.fret > 0 {
                (fret - p.fret).abs() as f32
            } else {
                0.0
            };
            cost += jump;
            cost += 0.5 * (string as f32 - p.string as f32).abs();
            if jump > 4.0 {
                cost += (jump - 4.0).powi(2);
            }
        }
        let cand = Placement { string, fret };
        if best.is_none_or(|(b, _)| cost < b) {
            best = Some((cost, cand));
        }
    }
    best.map(|(_, p)| p)
}

fn midi_to_pitch(midi: i32) -> (&'static str, i8, i8) {
    const NAMES: [(&str, i8); 12] = [
        ("C", 0),
        ("C", 1),
        ("D", 0),
        ("D", 1),
        ("E", 0),
        ("F", 0),
        ("F", 1),
        ("G", 0),
        ("G", 1),
        ("A", 0),
        ("A", 1),
        ("B", 0),
    ];
    let pc = midi.rem_euclid(12);
    let (step, alter) = NAMES[pc as usize];
    let octave = ((midi / 12) - 1) as i8;
    (step, alter, octave)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct QNote {
    start_tick: i32,
    dur_tick: i32,
    midi: i32,
    placement: Placement,
}

fn quantize(notes: &[Note], bpm: f32, divisions: i32) -> Vec<QNote> {
    let mut out = Vec::new();
    let mut prev: Option<Placement> = None;
    let mut last_end = 0i32;
    for n in notes {
        let Some(placement) = choose_placement(n.midi, prev) else {
            continue;
        };
        let start_q = ((n.start * bpm / 60.0) * divisions as f32).round() as i32;
        let dur_q = ((n.dur * bpm / 60.0) * divisions as f32).round().max(1.0) as i32;
        let start_tick = start_q.max(last_end); // evita solapamientos simples
        out.push(QNote {
            start_tick,
            dur_tick: dur_q,
            midi: n.midi,
            placement,
        });
        last_end = start_tick + dur_q;
        prev = Some(placement);
    }
    out
}

fn duration_type(ticks: i32, divisions: i32) -> (&'static str, i32) {
    let candidates: [(&str, i32, f32); 9] = [
        ("whole", 0, 4.0),
        ("half", 1, 3.0),
        ("half", 0, 2.0),
        ("quarter", 1, 1.5),
        ("quarter", 0, 1.0),
        ("eighth", 1, 0.75),
        ("eighth", 0, 0.5),
        ("16th", 1, 0.375),
        ("16th", 0, 0.25),
    ];
    let q = ticks as f32 / divisions as f32;
    let mut best = ("quarter", 0, f32::MAX);
    for (name, dots, quarters) in candidates {
        let diff = (q - quarters).abs();
        if diff < best.2 {
            best = (name, dots, diff);
        }
    }
    (best.0, best.1)
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[allow(clippy::too_many_arguments)]
fn push_note(
    out: &mut String,
    midi: i32,
    placement: Placement,
    dur: i32,
    divisions: i32,
    tie_start: bool,
    tie_stop: bool,
    indent: &str,
) {
    let (step, alter, octave) = midi_to_pitch(midi);
    let (dtype, dots) = duration_type(dur, divisions);
    out.push_str(&format!("{indent}<note>\n"));
    out.push_str(&format!("{indent}  <pitch>\n"));
    out.push_str(&format!("{indent}    <step>{step}</step>\n"));
    if alter != 0 {
        out.push_str(&format!("{indent}    <alter>{alter}</alter>\n"));
    }
    out.push_str(&format!("{indent}    <octave>{octave}</octave>\n"));
    out.push_str(&format!("{indent}  </pitch>\n"));
    out.push_str(&format!("{indent}  <duration>{dur}</duration>\n"));
    out.push_str(&format!("{indent}  <voice>1</voice>\n"));
    out.push_str(&format!("{indent}  <type>{dtype}</type>\n"));
    for _ in 0..dots {
        out.push_str(&format!("{indent}  <dot/>\n"));
    }
    if tie_stop {
        out.push_str(&format!("{indent}  <tie type=\"stop\"/>\n"));
    }
    if tie_start {
        out.push_str(&format!("{indent}  <tie type=\"start\"/>\n"));
    }
    out.push_str(&format!("{indent}  <notations>\n"));
    if tie_stop {
        out.push_str(&format!("{indent}    <tied type=\"stop\"/>\n"));
    }
    if tie_start {
        out.push_str(&format!("{indent}    <tied type=\"start\"/>\n"));
    }
    out.push_str(&format!("{indent}    <technical>\n"));
    out.push_str(&format!(
        "{indent}      <string>{}</string>\n",
        placement.string
    ));
    out.push_str(&format!("{indent}      <fret>{}</fret>\n", placement.fret));
    out.push_str(&format!("{indent}    </technical>\n"));
    out.push_str(&format!("{indent}  </notations>\n"));
    out.push_str(&format!("{indent}</note>\n"));
}

fn push_rest(out: &mut String, dur: i32, divisions: i32, indent: &str) {
    let (dtype, dots) = duration_type(dur, divisions);
    out.push_str(&format!("{indent}<note>\n"));
    out.push_str(&format!("{indent}  <rest/>\n"));
    out.push_str(&format!("{indent}  <duration>{dur}</duration>\n"));
    out.push_str(&format!("{indent}  <voice>1</voice>\n"));
    out.push_str(&format!("{indent}  <type>{dtype}</type>\n"));
    for _ in 0..dots {
        out.push_str(&format!("{indent}  <dot/>\n"));
    }
    out.push_str(&format!("{indent}</note>\n"));
}

fn open_measure(out: &mut String, measure_no: i32) {
    out.push_str(&format!("    <measure number=\"{}\">\n", measure_no));
}

fn close_measure(out: &mut String) {
    out.push_str("    </measure>\n");
}

fn emit_rest_split(
    out: &mut String,
    mut remaining: i32,
    cursor: &mut i32,
    measure_ticks: i32,
    divisions: i32,
    measure_no: &mut i32,
) {
    let indent = "      ";
    while remaining > 0 {
        let in_measure = *cursor % measure_ticks;
        let left_in_measure = measure_ticks - in_measure;
        let chunk = remaining.min(left_in_measure);
        push_rest(out, chunk, divisions, indent);
        *cursor += chunk;
        remaining -= chunk;
        if *cursor % measure_ticks == 0 && remaining > 0 {
            close_measure(out);
            *measure_no += 1;
            open_measure(out, *measure_no);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_note_split(
    out: &mut String,
    midi: i32,
    placement: Placement,
    mut remaining: i32,
    cursor: &mut i32,
    measure_ticks: i32,
    divisions: i32,
    measure_no: &mut i32,
) {
    let indent = "      ";
    let mut tie_stop = false;
    while remaining > 0 {
        let in_measure = *cursor % measure_ticks;
        let left_in_measure = measure_ticks - in_measure;
        let chunk = remaining.min(left_in_measure);
        let will_continue = remaining > chunk;
        push_note(
            out,
            midi,
            placement,
            chunk,
            divisions,
            will_continue,
            tie_stop,
            indent,
        );
        *cursor += chunk;
        remaining -= chunk;
        tie_stop = will_continue;
        if *cursor % measure_ticks == 0 && remaining > 0 {
            close_measure(out);
            *measure_no += 1;
            open_measure(out, *measure_no);
        }
    }
}

/// Exporta notas a MusicXML 4.0 (score-partwise) para bajo 4 cuerdas EADG.
///
/// - `bpm`: tempo usado para cuantizar start/dur.
/// - `divisions`: divisiones por negra (p.ej. 4 = resolución de semicorchea).
pub fn export_musicxml(notes: &[Note], bpm: f32, divisions: i32) -> String {
    let bpm = if bpm.is_finite() && bpm > 0.0 {
        bpm
    } else {
        120.0
    };
    let divisions = divisions.max(1);
    let time_beats = 4i32;
    let time_beat_type = 4i32;
    let measure_ticks = divisions * time_beats;
    let qnotes = quantize(notes, bpm, divisions);

    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<!DOCTYPE score-partwise PUBLIC \"-//Recordare//DTD MusicXML 4.0 Partwise//EN\" \"http://www.musicxml.org/dtds/partwise.dtd\">\n");
    out.push_str("<score-partwise version=\"4.0\">\n");
    out.push_str("  <work>\n");
    out.push_str("    <work-title>Basstab Export</work-title>\n");
    out.push_str("  </work>\n");
    out.push_str("  <identification>\n");
    out.push_str("    <encoding>\n");
    out.push_str("      <software>basstab</software>\n");
    out.push_str("      <encoding-date>2026-12-13</encoding-date>\n");
    out.push_str("    </encoding>\n");
    out.push_str("  </identification>\n");
    out.push_str("  <part-list>\n");
    out.push_str("    <score-part id=\"P1\">\n");
    out.push_str("      <part-name>Bass</part-name>\n");
    out.push_str("      <part-abbreviation>Bs.</part-abbreviation>\n");
    out.push_str("      <score-instrument id=\"P1-I1\">\n");
    out.push_str("        <instrument-name>Electric Bass</instrument-name>\n");
    out.push_str("      </score-instrument>\n");
    out.push_str("      <midi-instrument id=\"P1-I1\">\n");
    out.push_str("        <midi-channel>1</midi-channel>\n");
    out.push_str("        <midi-program>34</midi-program>\n");
    out.push_str("      </midi-instrument>\n");
    out.push_str("    </score-part>\n");
    out.push_str("  </part-list>\n");
    out.push_str("  <part id=\"P1\">\n");

    let mut measure_no = 1i32;
    open_measure(&mut out, measure_no);
    out.push_str("      <attributes>\n");
    out.push_str(&format!("        <divisions>{}</divisions>\n", divisions));
    out.push_str("        <key>\n");
    out.push_str("          <fifths>0</fifths>\n");
    out.push_str("        </key>\n");
    out.push_str("        <time>\n");
    out.push_str(&format!("          <beats>{}</beats>\n", time_beats));
    out.push_str(&format!(
        "          <beat-type>{}</beat-type>\n",
        time_beat_type
    ));
    out.push_str("        </time>\n");
    out.push_str("        <clef>\n");
    out.push_str("          <sign>F</sign>\n");
    out.push_str("          <line>4</line>\n");
    out.push_str("        </clef>\n");
    out.push_str("        <staff-details>\n");
    out.push_str("          <staff-lines>4</staff-lines>\n");
    for (i, (step, alter, octave)) in TUNING.iter().enumerate() {
        let line = i + 1;
        out.push_str(&format!("          <staff-tuning line=\"{}\">\n", line));
        out.push_str(&format!(
            "            <tuning-step>{}</tuning-step>\n",
            xml_escape(step)
        ));
        if *alter != 0 {
            out.push_str(&format!(
                "            <tuning-alter>{}</tuning-alter>\n",
                alter
            ));
        }
        out.push_str(&format!(
            "            <tuning-octave>{}</tuning-octave>\n",
            octave
        ));
        out.push_str("          </staff-tuning>\n");
    }
    out.push_str("        </staff-details>\n");
    out.push_str("      </attributes>\n");
    out.push_str("      <direction placement=\"above\">\n");
    out.push_str("        <direction-type>\n");
    out.push_str("          <metronome>\n");
    out.push_str("            <beat-unit>quarter</beat-unit>\n");
    out.push_str(&format!(
        "            <per-minute>{}</per-minute>\n",
        (bpm.round() as i32).max(1)
    ));
    out.push_str("          </metronome>\n");
    out.push_str("        </direction-type>\n");
    out.push_str(&format!("        <sound tempo=\"{}\"/>\n", bpm));
    out.push_str("      </direction>\n");

    let mut cursor = 0i32;
    for (idx, qn) in qnotes.iter().enumerate() {
        let start = qn.start_tick.max(cursor);
        if start > cursor {
            emit_rest_split(
                &mut out,
                start - cursor,
                &mut cursor,
                measure_ticks,
                divisions,
                &mut measure_no,
            );
        }
        // Si estamos en borde de compás, la medida actual debe estar abierta.
        if cursor % measure_ticks == 0 && cursor != 0 && out.ends_with("    </measure>\n") {
            measure_no += 1;
            open_measure(&mut out, measure_no);
        }
        emit_note_split(
            &mut out,
            qn.midi,
            qn.placement,
            qn.dur_tick,
            &mut cursor,
            measure_ticks,
            divisions,
            &mut measure_no,
        );
        let is_last = idx + 1 == qnotes.len();
        if cursor % measure_ticks == 0 && !is_last {
            close_measure(&mut out);
            measure_no += 1;
            open_measure(&mut out, measure_no);
        }
    }

    if qnotes.is_empty() {
        push_rest(&mut out, measure_ticks, divisions, "      ");
        cursor = measure_ticks;
    }

    if cursor % measure_ticks != 0 {
        let left = measure_ticks - (cursor % measure_ticks);
        emit_rest_split(
            &mut out,
            left,
            &mut cursor,
            measure_ticks,
            divisions,
            &mut measure_no,
        );
    }

    if !out.ends_with("    </measure>\n") {
        close_measure(&mut out);
    }
    // Evitar medida extra vacía si se abrió de más
    let dangling = format!("    <measure number=\"{}\">\n    </measure>\n", measure_no);
    if out.ends_with(&dangling) {
        let n = out.len() - dangling.len();
        // solo recortar si hay al menos otra medida antes
        if out[..n].contains("<measure number=\"1\">") {
            out.truncate(n);
        }
    }

    out.push_str("  </part>\n");
    out.push_str("</score-partwise>\n");
    out
}

/// Exporta con valores por defecto (120 BPM, divisions=4).
pub fn export_musicxml_default(notes: &[Note]) -> String {
    export_musicxml(notes, 120.0, 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_notes() -> Vec<Note> {
        vec![
            Note {
                start: 0.0,
                dur: 0.5,
                midi: 40,
            }, // E2
            Note {
                start: 0.5,
                dur: 0.5,
                midi: 43,
            }, // G2
            Note {
                start: 1.0,
                dur: 0.5,
                midi: 45,
            }, // A2
            Note {
                start: 1.5,
                dur: 0.5,
                midi: 47,
            }, // B2
        ]
    }

    #[test]
    fn basic_structure_and_header() {
        let xml = export_musicxml_default(&sample_notes());
        assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(xml.contains("<!DOCTYPE score-partwise PUBLIC \"-//Recordare//DTD MusicXML 4.0 Partwise//EN\" \"http://www.musicxml.org/dtds/partwise.dtd\">"));
        assert!(xml.contains("<score-partwise version=\"4.0\">"));
        assert!(xml.contains("</score-partwise>"));
        assert!(xml.contains("<part-name>Bass</part-name>"));
        assert!(xml.contains("<midi-program>34</midi-program>"));
    }

    #[test]
    fn has_bass_tuning_four_strings() {
        let xml = export_musicxml_default(&sample_notes());
        assert!(xml.contains("<staff-lines>4</staff-lines>"));
        assert!(xml.contains("<staff-tuning line=\"1\">"));
        assert!(xml.contains("<tuning-step>G</tuning-step>"));
        assert!(xml.contains("<tuning-octave>2</tuning-octave>"));
        assert!(xml.contains("<staff-tuning line=\"4\">"));
        assert!(xml.contains("<tuning-step>E</tuning-step>"));
        assert!(xml.contains("<tuning-octave>1</tuning-octave>"));
    }

    #[test]
    fn notes_have_tab_technical_fields() {
        let xml = export_musicxml_default(&sample_notes());
        assert!(xml.contains("<technical>"));
        assert!(xml.contains("<string>"));
        assert!(xml.contains("<fret>"));
        // E2 (midi 40) en cuerda 4 (E) es traste 12, o cuerda 3 (A) traste 7 etc.
        // Solo verificamos que haya pares string/fret válidos.
        let string_count = xml.matches("<string>").count();
        let fret_count = xml.matches("<fret>").count();
        assert_eq!(string_count, fret_count);
        assert!(string_count >= 4);
    }

    #[test]
    fn emits_measures_and_duration() {
        let xml = export_musicxml_default(&sample_notes());
        assert!(xml.contains("<measure number=\"1\">"));
        assert!(xml.contains("<divisions>4</divisions>"));
        assert!(xml.contains("<beats>4</beats>"));
        assert!(xml.contains("<beat-type>4</beat-type>"));
        assert!(xml.contains("<duration>"));
        assert!(xml.contains("<type>"));
    }

    #[test]
    fn rest_fills_empty_song() {
        let xml = export_musicxml_default(&[]);
        assert!(xml.contains("<rest/>"));
        assert!(xml.contains("<measure number=\"1\">"));
    }

    #[test]
    fn note_crossing_measure_gets_tie() {
        // nota que empieza en beat 3.5 (tick 14 con divisions 4) y dura 2 negras (8 ticks) cruza compás
        let notes = vec![Note {
            start: 1.75,
            dur: 1.0,
            midi: 40,
        }];
        let xml = export_musicxml(&notes, 120.0, 4);
        assert!(xml.contains("<tie type=\"start\"/>"));
        assert!(xml.contains("<tie type=\"stop\"/>"));
        assert!(xml.contains("<tied type=\"start\"/>"));
        assert!(xml.contains("<tied type=\"stop\"/>"));
        assert!(xml.contains("<measure number=\"2\">"));
    }

    #[test]
    fn pitch_mapping_uses_alter() {
        // F#2 = midi 42
        let (step, alter, octave) = midi_to_pitch(42);
        assert_eq!(step, "F");
        assert_eq!(alter, 1);
        assert_eq!(octave, 2);
    }

    #[test]
    fn placement_prefers_open_or_low_fret() {
        let p = choose_placement(43, None).unwrap(); // G2 open string
        assert_eq!(p.string, 1);
        assert_eq!(p.fret, 0);
    }

    #[test]
    fn xml_is_balanced_enough() {
        let xml = export_musicxml_default(&sample_notes());
        assert_eq!(xml.matches("<score-partwise").count(), 1);
        assert_eq!(xml.matches("</score-partwise>").count(), 1);
        assert_eq!(xml.matches("<part id=\"P1\">").count(), 1);
        assert_eq!(xml.matches("</part>").count(), 1);
        // cada <note> cerrado
        assert_eq!(
            xml.matches("<note>").count(),
            xml.matches("</note>").count()
        );
        assert_eq!(
            xml.matches("<measure ").count(),
            xml.matches("</measure>").count()
        );
    }
}
