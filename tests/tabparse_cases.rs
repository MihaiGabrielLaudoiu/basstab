use basstab::eval::EvalNote;
use basstab::tabparse;

fn midi(name: &str, fret: i32) -> i32 {
    let open = match name {
        "B" => 23,
        "E" => 28,
        "A" => 33,
        "D" => 38,
        "G" => 43,
        _ => panic!("bad name"),
    };
    open + fret
}

#[test]
fn parse_simple_4_string_one_bar() {
    let tab = r#"
G|---|
D|-2-|
A|---|
E|---|
"#;
    let p = tabparse::parse_tab(tab).expect("parse");
    assert_eq!(p.tuning, vec![28, 33, 38, 43]);
    assert_eq!(p.string_names, vec!["E", "A", "D", "G"]);
    assert_eq!(p.notes.len(), 1);
    let n = &p.notes[0];
    assert_eq!(n.string, 2); // D
    assert_eq!(n.fret, 2);
    assert_eq!(n.midi, midi("D", 2));
    assert_eq!(n.bar, 0);
    assert_eq!(n.col, 1);
}

#[test]
fn parse_multiple_notes_and_double_digit() {
    let tab = r#"
G|----------|
D|--2---12--|
A|--0-------|
E|----------|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    assert_eq!(p.notes.len(), 3);
    // order: bar, col, string
    assert_eq!(p.notes[0].string, 1); // A
    assert_eq!(p.notes[0].fret, 0);
    assert_eq!(p.notes[0].col, 2);
    assert_eq!(p.notes[1].string, 2); // D
    assert_eq!(p.notes[1].fret, 2);
    assert_eq!(p.notes[1].col, 2);
    assert_eq!(p.notes[2].string, 2); // D
    assert_eq!(p.notes[2].fret, 12);
    assert_eq!(p.notes[2].col, 6);
    assert_eq!(p.notes[2].midi, midi("D", 12));
}

#[test]
fn parse_tolerates_hammer_pull_slide_bend_noise() {
    let tab = r#"
G|----------------|
D|--2h4p2---------|
A|--------3/5-----|
E|--0b1------7\5--|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    // D: 2,4,2 ; A: 3,5 ; E: 0,1,7,5
    let frets: Vec<(usize, i32)> = p.notes.iter().map(|n| (n.string, n.fret)).collect();
    assert!(frets.contains(&(2, 2)));
    assert!(frets.contains(&(2, 4)));
    assert!(frets.contains(&(1, 3)));
    assert!(frets.contains(&(1, 5)));
    assert!(frets.contains(&(0, 0)));
    assert!(frets.contains(&(0, 1)));
    assert!(frets.contains(&(0, 7)));
    assert!(frets.contains(&(0, 5)));
    // total 9
    assert_eq!(p.notes.len(), 9);
}

#[test]
fn parse_multiple_bars() {
    let tab = r#"
G|---|---|
D|---|---|
A|-3-|-5-|
E|---|---|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    assert_eq!(p.notes.len(), 2);
    assert_eq!(p.notes[0].bar, 0);
    assert_eq!(p.notes[0].fret, 3);
    assert_eq!(p.notes[1].bar, 1);
    assert_eq!(p.notes[1].fret, 5);
    // mismas columnas relativas
    assert_eq!(p.notes[0].col, p.notes[1].col);
}

#[test]
fn parse_multiple_blocks_in_sequence() {
    // dos bloques separados por una linea en blanco: segundo continua compases
    let tab = r#"
G|---|
D|---|
A|-2-|
E|---|

G|---|
D|---|
A|-4-|
E|---|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    assert_eq!(p.notes.len(), 2);
    assert_eq!(p.notes[0].fret, 2);
    assert_eq!(p.notes[0].bar, 0);
    assert_eq!(p.notes[1].fret, 4);
    assert_eq!(p.notes[1].bar, 1);
}

#[test]
fn parse_5_string_beadg() {
    let tab = r#"
G|----|
D|----|
A|----|
E|----|
B|--3-|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    assert_eq!(p.tuning, vec![23, 28, 33, 38, 43]);
    assert_eq!(p.string_names, vec!["B", "E", "A", "D", "G"]);
    assert_eq!(p.notes.len(), 1);
    assert_eq!(p.notes[0].string, 0); // B
    assert_eq!(p.notes[0].fret, 3);
    assert_eq!(p.notes[0].midi, 23 + 3);
}

#[test]
fn parse_ignores_lyrics_and_headers() {
    let tab = r#"
Intro (bajo)
G|---------|
D|---------|
A|-----3---|
E|-1-------|
   let ring
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    assert_eq!(p.notes.len(), 2);
    assert_eq!(p.notes[0].fret, 1);
    assert_eq!(p.notes[0].string, 0);
    assert_eq!(p.notes[1].fret, 3);
    assert_eq!(p.notes[1].string, 1);
}

#[test]
fn parse_repetition_markers_and_spacing() {
    let tab = r#"
G|:---|---:|
D|:---|---:|
A|:--2|3--:|
E|:---|---:|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    // debe encontrar las dos notas aunque haya ':'
    let frets: Vec<i32> = p.notes.iter().map(|n| n.fret).collect();
    assert!(frets.contains(&2));
    assert!(frets.contains(&3));
}

#[test]
fn to_eval_notes_uniform_grid_timing() {
    let tab = r#"
G|--------|
D|--------|
A|--0--2--|
E|--------|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    // 1 compas, 8 columnas de contenido. cols_per_beat=2 => 4 beats por compas (4/4), 8 cols total
    let ev = p.to_eval_notes(120.0, 2);
    assert_eq!(ev.len(), 2);
    // sec_per_col = 60/120/2 = 0.25s
    assert!((ev[0].start_s - (2.0 * 0.25)).abs() < 1e-6);
    assert!((ev[1].start_s - (5.0 * 0.25)).abs() < 1e-6);
    assert_eq!(ev[0].midi, 33);
    assert_eq!(ev[0].string, Some(1));
    assert_eq!(ev[0].fret, Some(0));
    assert_eq!(ev[1].midi, 35);
}

#[test]
fn to_eval_notes_multi_bar_timing() {
    let tab = r#"
G|----|----|
D|----|----|
A|1---|---5|
E|----|----|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    let ev = p.to_eval_notes(60.0, 2);
    assert_eq!(ev.len(), 2);
    // 60 bpm, 2 cols per beat => 0.5s per col. 4 cols por bar => 2s por bar
    assert!((ev[0].start_s - 0.0).abs() < 1e-6);
    let bar1_start = 4.0 * 0.5; // 2.0s
    assert!((ev[1].start_s - (bar1_start + 3.0 * 0.5)).abs() < 1e-6);
}

#[test]
fn parse_tab_to_eval_convenience() {
    let tab = "G|--5-|\nD|----|\nA|----|\nE|----|\n";
    let ev = tabparse::parse_tab_to_eval(tab, 100.0, 4).unwrap();
    assert_eq!(ev.len(), 1);
    assert_eq!(
        ev[0],
        EvalNote::with_tab(2.0 * (60.0 / 100.0 / 4.0), 48, 3, 5)
    );
}

#[test]
fn parse_realistic_riff_format() {
    // formato comun: titulo + afinacion + compases con simbolos
    let tab = r#"
Bass riff - 120bpm
G|----------------|----------------|
D|----------------|----------------|
A|--3-3---3-5-3---|--3-3---3-5-3---|
E|----------------|----------------|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    assert_eq!(p.tuning, vec![28, 33, 38, 43]);
    // 5 notas por compas x 2 compases = 10
    assert_eq!(p.notes.len(), 10);
    assert!(p.notes.iter().all(|n| n.string == 1)); // todos en A
    assert!(p.notes.iter().all(|n| n.midi == 36 || n.midi == 38)); // 3 o 5 en A
    let bars: Vec<usize> = p.notes.iter().map(|n| n.bar).collect();
    assert!(bars.contains(&0));
    assert!(bars.contains(&1));
}

#[test]
fn parse_chord_like_simultaneous_notes() {
    let tab = r#"
G|---|
D|-2-|
A|-2-|
E|---|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    assert_eq!(p.notes.len(), 2);
    // misma columna, cuerdas distintas
    assert_eq!(p.notes[0].col, p.notes[1].col);
    assert_ne!(p.notes[0].string, p.notes[1].string);
}

#[test]
fn parse_with_x_dead_notes() {
    let tab = r#"
G|------|
D|------|
A|--x-3-|
E|------|
"#;
    let p = tabparse::parse_tab(tab).unwrap();
    // x se ignora como ruido, 3 se parsea
    assert_eq!(p.notes.len(), 1);
    assert_eq!(p.notes[0].fret, 3);
}

#[test]
fn parse_lowercase_name_and_colon_separator() {
    let tab = "g|--0-|\nd|----|\na|----|\ne|----|\n";
    let p = tabparse::parse_tab(tab).unwrap();
    assert_eq!(p.notes.len(), 1);
    assert_eq!(p.notes[0].midi, 43);
}

#[test]
fn parse_error_when_no_tab_lines() {
    let err = tabparse::parse_tab("hello world\nno tabs here").unwrap_err();
    assert!(err.contains("no se detectaron"));
}

#[test]
fn parse_digit_runs_split_when_not_valid_fret() {
    // algunas tabs compactan notas seguidas sin guiones: "53" son trastes 5 y 3,
    // "76797" son 7,6,7,9,7; "12" sigue siendo un solo traste de dos digitos.
    let tab = "G|----------|\nD|--53-76797|\nA|----------|\nE|----------|\n";
    let p = tabparse::parse_tab(tab).unwrap();
    let frets: Vec<i32> = p.notes.iter().map(|n| n.fret).collect();
    assert_eq!(frets, vec![5, 3, 7, 6, 7, 9, 7]);
    let tab2 = "G|----|\nD|-12-|\nA|----|\nE|----|\n";
    let p2 = tabparse::parse_tab(tab2).unwrap();
    assert_eq!(p2.notes[0].fret, 12);
}
