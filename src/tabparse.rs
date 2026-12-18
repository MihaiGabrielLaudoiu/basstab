//! Parser de tablatura ASCII de bajo (4 cuerdas EADG, 5 cuerdas BEADG).
//!
//! Extrae notas `{bar, col, string, fret, midi}` y las convierte a
//! `eval::EvalNote` con tiempos aproximados sobre una rejilla uniforme
//! por columna a un BPM dado. Tolerante a ruido: h/p/\//\\, b, r, x,
//! ~, ^, (), letras sueltas y numeros de 2 digitos.

use crate::eval::EvalNote;

/// Nota parseada desde una tablatura ASCII.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabNote {
    pub bar: usize,
    pub col: usize,
    /// Indice de cuerda: 0 = mas grave (E en 4c, B en 5c).
    pub string: usize,
    pub fret: i32,
    pub midi: i32,
}

/// Resultado del parseo de una tablatura.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTab {
    /// MIDI al aire por cuerda, grave -> aguda.
    pub tuning: Vec<i32>,
    /// Nombres de cuerda, grave -> aguda (ej. ["E","A","D","G"]).
    pub string_names: Vec<String>,
    pub notes: Vec<TabNote>,
    /// Columnas de rejilla por compas (en orden de aparicion).
    pub columns_per_bar: Vec<usize>,
}

impl ParsedTab {
    /// Convierte a notas de evaluacion con rejilla uniforme por columna.
    ///
    /// `cols_per_beat`: cuantas columnas equivalen a un pulso (negra).
    /// El tiempo es `bar_offset + col * 60 / bpm / cols_per_beat`.
    pub fn to_eval_notes(&self, bpm: f64, cols_per_beat: usize) -> Vec<EvalNote> {
        let cpb = cols_per_beat.max(1) as f64;
        let sec_per_col = 60.0 / bpm.max(1.0) / cpb;
        let mut bar_start = 0.0f64;
        let mut bar_starts: Vec<f64> = Vec::new();
        for &cols in &self.columns_per_bar {
            bar_starts.push(bar_start);
            bar_start += cols.max(1) as f64 * sec_per_col;
        }
        let mut out = Vec::with_capacity(self.notes.len());
        for n in &self.notes {
            let t = if let Some(&bs) = bar_starts.get(n.bar) {
                bs + n.col as f64 * sec_per_col
            } else {
                let last = bar_starts.last().copied().unwrap_or(0.0);
                let width =
                    self.columns_per_bar.last().copied().unwrap_or(1).max(1) as f64 * sec_per_col;
                last + (n.bar.saturating_sub(bar_starts.len())) as f64 * width
                    + n.col as f64 * sec_per_col
            };
            out.push(EvalNote::with_tab(t, n.midi, n.string, n.fret));
        }
        out.sort_by(|a, b| {
            a.start_s
                .total_cmp(&b.start_s)
                .then(a.string.cmp(&b.string))
                .then(a.midi.cmp(&b.midi))
        });
        out
    }
}

#[derive(Debug, Clone)]
struct RawLine {
    name: String,
    cells: String,
}

fn name_to_open(name: &str) -> Option<i32> {
    match name.to_ascii_uppercase().as_str() {
        "B" => Some(23), // B0
        "E" => Some(28), // E1
        "A" => Some(33), // A1
        "D" => Some(38), // D2
        "G" => Some(43), // G2
        "C" => Some(36), // C2 (drop C / alt) - not in default supported set but harmless to recognize
        _ => None,
    }
}

fn tuning_for_names(names: &[String]) -> Option<(Vec<i32>, Vec<String>)> {
    let mut pairs: Vec<(i32, String)> = Vec::new();
    for n in names {
        let open = name_to_open(n)?;
        pairs.push((open, n.to_ascii_uppercase()));
    }
    pairs.sort_by_key(|(m, _)| *m);
    let opens: Vec<i32> = pairs.iter().map(|(m, _)| *m).collect();
    let ok = opens == vec![28, 33, 38, 43] || opens == vec![23, 28, 33, 38, 43];
    if !ok {
        return None;
    }
    let names_out = pairs.iter().map(|(_, n)| n.clone()).collect();
    Some((opens, names_out))
}

fn parse_string_line(line: &str) -> Option<RawLine> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let mut chars = trimmed.chars().peekable();
    while matches!(chars.peek(), Some(' ' | '\t')) {
        chars.next();
    }
    let mut label = String::new();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_alphabetic() {
            label.push(c);
            chars.next();
        } else {
            break;
        }
    }
    if label.len() != 1 {
        return None;
    }
    name_to_open(&label)?;
    let rest: String = chars.collect();
    let rest_trim = rest.trim_start_matches([' ', '\t']);
    if let Some(pos) = rest_trim.find(['|', ':']) {
        let after = &rest_trim[pos + 1..];
        return Some(RawLine {
            name: label.to_ascii_uppercase(),
            cells: after.to_string(),
        });
    }
    // linea tipo "E---3---5---" sin barra inicial
    let dash_count = rest_trim.chars().filter(|&c| c == '-').count();
    let digit_count = rest_trim.chars().filter(|c| c.is_ascii_digit()).count();
    if dash_count >= 3 && (digit_count > 0 || dash_count >= 5) {
        return Some(RawLine {
            name: label.to_ascii_uppercase(),
            cells: rest_trim.to_string(),
        });
    }
    None
}

/// Normaliza guiones tipograficos a `-` (algunas tabs usan `—` U+2014).
pub fn normalize_tab_text(input: &str) -> String {
    input.replace(['\u{2014}', '\u{2013}', '\u{2212}'], "-")
}

/// Parsea una tablatura ASCII.
pub fn parse_tab(input: &str) -> Result<ParsedTab, String> {
    let normalized = normalize_tab_text(input);
    let lines: Vec<&str> = normalized.lines().collect();
    let mut notes: Vec<TabNote> = Vec::new();
    let mut columns_per_bar: Vec<usize> = Vec::new();
    let mut tuning: Vec<i32> = Vec::new();
    let mut string_names: Vec<String> = Vec::new();
    let mut saw_block = false;
    let mut global_bar_offset: usize = 0;

    let mut i = 0usize;
    while i < lines.len() {
        // recolectar bloque contiguo de lineas de cuerda
        let mut block: Vec<RawLine> = Vec::new();
        let mut j = i;
        while j < lines.len() {
            let line = lines[j];
            if let Some(raw) = parse_string_line(line) {
                // si repetimos nombre, cerramos bloque anterior
                if block.iter().any(|b| b.name == raw.name) {
                    break;
                }
                block.push(raw);
                j += 1;
                continue;
            }
            if block.is_empty() {
                j += 1;
                i = j;
                continue;
            } else {
                break;
            }
        }
        if block.is_empty() {
            if j >= lines.len() {
                break;
            }
            i = j.max(i + 1);
            continue;
        }
        i = j;

        // Determinar afinacion por el conjunto de nombres
        let names: Vec<String> = block.iter().map(|b| b.name.clone()).collect();
        let (block_tuning, block_names) = match tuning_for_names(&names) {
            Some(t) => t,
            None => continue, // bloque no reconocido (p.ej. guitarra), ignorar
        };
        if !saw_block {
            tuning = block_tuning.clone();
            string_names = block_names.clone();
            saw_block = true;
        } else if block_tuning != tuning {
            // cambio de afinacion no soportado en el mismo parseo
            return Err("afinacion inconsistente entre bloques".into());
        }

        // mapear nombre -> indice de cuerda (0 = grave)
        let name_to_idx = |name: &str| -> Option<usize> {
            let up = name.to_ascii_uppercase();
            string_names.iter().position(|n| n == &up)
        };

        // normalizar longitudes
        let width = block
            .iter()
            .map(|b| b.cells.chars().count())
            .max()
            .unwrap_or(0);
        if width == 0 {
            continue;
        }
        let mut grids: Vec<(usize, Vec<char>)> = Vec::new(); // (string_idx, chars)
        for b in &block {
            let Some(sidx) = name_to_idx(&b.name) else {
                continue;
            };
            let mut chars: Vec<char> = b.cells.chars().collect();
            while chars.len() < width {
                chars.push('-');
            }
            grids.push((sidx, chars));
        }
        if grids.is_empty() {
            continue;
        }

        // Identificar columnas que son barras (todas '|', ':' o alineadas como separador)
        let mut bar_boundaries: Vec<usize> = Vec::new(); // indices de columna que son barra
        for col in 0..width {
            let mut bar_count = 0usize;
            let mut non_space = 0usize;
            for (_, chars) in &grids {
                let c = chars[col];
                if c == '|' || c == ':' {
                    bar_count += 1;
                }
                if c != ' ' {
                    non_space += 1;
                }
            }
            // barra si la mayoria de cuerdas tiene '|' o ':', o si todas lo tienen
            if bar_count >= grids.len() && bar_count > 0 {
                bar_boundaries.push(col);
            } else if bar_count > 0 && bar_count == non_space && bar_count >= 2 {
                // algunas lineas pueden ser mas cortas
                bar_boundaries.push(col);
            }
        }

        // Construir segmentos de compas: entre barras
        // Si no hay barras, todo es un compas
        let mut segments: Vec<(usize, usize)> = Vec::new(); // [start, end)
        if bar_boundaries.is_empty() {
            segments.push((0, width));
        } else {
            let mut prev = 0usize;
            for &b in &bar_boundaries {
                if b > prev {
                    segments.push((prev, b));
                }
                prev = b + 1;
            }
            if prev < width {
                segments.push((prev, width));
            }
        }

        // Para decidir repeticion de compas simple ( |: ... :| o || ... || con % ) - no especial,
        // solo parseamos contenido. Las marcas de repeticion quedan como ruido.
        // Calcular ancho de compas en "columnas de rejilla" (columnas de contenido, excluyendo barras)
        for (seg_idx, (start, end)) in segments.iter().enumerate() {
            let seg_width = end.saturating_sub(*start);
            if seg_width == 0 {
                continue;
            }
            let bar_index = global_bar_offset + seg_idx;
            // asegurar columns_per_bar tiene espacio
            while columns_per_bar.len() <= bar_index {
                columns_per_bar.push(seg_width);
            }
            // si ya existe (de otro bloque alineado), mantenemos el max para estabilidad
            if columns_per_bar[bar_index] == 0 {
                columns_per_bar[bar_index] = seg_width;
            } else {
                // mantener el primero no-cero; consistencia entre bloques
            }

            // extraer notas de cada cuerda en este segmento
            for (sidx, chars) in &grids {
                let mut col = 0usize;
                while col < seg_width {
                    let abs = start + col;
                    if abs >= chars.len() {
                        break;
                    }
                    let c = chars[abs];
                    if c.is_ascii_digit() {
                        // Traste de 1 o 2 digitos (0..=24). Un par de digitos
                        // que no forma un traste valido (p.ej. "53") son dos
                        // notas seguidas; un cero inicial nunca forma decena.
                        let mut fret = c.to_digit(10).unwrap() as i32;
                        let mut step = 1usize;
                        if c != '0' && col + 1 < seg_width {
                            let c2 = chars[start + col + 1];
                            if c2.is_ascii_digit() {
                                if let Ok(two) = format!("{c}{c2}").parse::<i32>() {
                                    if two <= 24 {
                                        fret = two;
                                        step = 2;
                                    }
                                }
                            }
                        }
                        let midi = tuning[*sidx] + fret;
                        notes.push(TabNote {
                            bar: bar_index,
                            col,
                            string: *sidx,
                            fret,
                            midi,
                        });
                        col += step;
                        continue;
                    }
                    // ruido reconocido se ignora: h p / \ b r x ~ ^ ( ) * | : . = '
                    col += 1;
                }
            }
        }

        global_bar_offset += segments.len();
    }

    if !saw_block {
        return Err(
            "no se detectaron lineas de tablatura (esperaba G|... D|... A|... E|...)".into(),
        );
    }

    // Limpiar columns_per_bar de ceros
    for v in &mut columns_per_bar {
        if *v == 0 {
            *v = 1;
        }
    }
    // dedupe: si un bloque siguiente repite el patron de barras ya visto, global_bar_offset
    // ya avanzo; esto es correcto. Para bloques verticalmente apilados (mismo compas repetido
    // en otra linea de la partitura), los segmentos de cada bloque se apilan en secuencia.
    // Eso es lo esperado: parseamos en orden de lectura.

    // Orden estable
    notes.sort_by(|a, b| {
        a.bar
            .cmp(&b.bar)
            .then(a.col.cmp(&b.col))
            .then(a.string.cmp(&b.string))
    });

    Ok(ParsedTab {
        tuning,
        string_names,
        notes,
        columns_per_bar,
    })
}

/// Conveniencia: parsea y devuelve notas de evaluacion directamente.
pub fn parse_tab_to_eval(
    input: &str,
    bpm: f64,
    cols_per_beat: usize,
) -> Result<Vec<EvalNote>, String> {
    let tab = parse_tab(input)?;
    Ok(tab.to_eval_notes(bpm, cols_per_beat))
}
