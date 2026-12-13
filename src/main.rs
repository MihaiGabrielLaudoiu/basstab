//! Spike: bass stem wav -> notes (YIN) -> EADG fret DP -> ASCII tab.
use basstab::pipeline;
use std::env;

const OPEN: [i32; 4] = [28, 33, 38, 43]; // E1 A1 D2 G2
const MAX_FRET: i32 = 20;
const DECIM: usize = 4;
const HOP_S: f32 = 0.010;

struct Note {
    start: f32,
    dur: f32,
    midi: i32,
}

fn read_mono(path: &str) -> (Vec<f32>, f32) {
    let mut r = hound::WavReader::open(path).expect("wav");
    let spec = r.spec();
    let ch = spec.channels as usize;
    let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().map(|s| s.unwrap()).collect(),
        hound::SampleFormat::Int => r
            .samples::<i32>()
            .map(|s| s.unwrap() as f32 / max)
            .collect(),
    };
    let mono: Vec<f32> = raw
        .chunks(ch)
        .map(|c| c.iter().sum::<f32>() / ch as f32)
        .collect();
    let dec: Vec<f32> = mono
        .chunks(DECIM)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    (dec, spec.sample_rate as f32 / DECIM as f32)
}

/// YIN on one frame; returns (freq, clarity) or None when unvoiced.
fn yin(frame: &[f32], sr: f32) -> Option<(f32, f32)> {
    let w = frame.len() / 2;
    let tau_max = (sr / 30.0) as usize;
    let tau_min = (sr / 400.0) as usize;
    if tau_max >= w {
        return None;
    }
    let mut d = vec![0f32; tau_max + 1];
    for tau in 1..=tau_max {
        d[tau] = (0..w).map(|i| (frame[i] - frame[i + tau]).powi(2)).sum();
    }
    let mut run = 0f32;
    let mut cmnd = vec![1f32; tau_max + 1];
    for tau in 1..=tau_max {
        run += d[tau];
        cmnd[tau] = d[tau] * tau as f32 / run.max(1e-9);
    }
    let mut tau = tau_min.max(2);
    while tau < tau_max {
        if cmnd[tau] < 0.15 {
            while tau + 1 < tau_max && cmnd[tau + 1] < cmnd[tau] {
                tau += 1;
            }
            let (a, b, c) = (cmnd[tau - 1], cmnd[tau], cmnd[tau + 1]);
            let den = a - 2.0 * b + c;
            let off = if den.abs() > 1e-9 {
                0.5 * (a - c) / den
            } else {
                0.0
            };
            return Some((sr / (tau as f32 + off), 1.0 - b));
        }
        tau += 1;
    }
    None
}

fn detect_notes(x: &[f32], sr: f32) -> Vec<Note> {
    let win = 1024;
    let hop = (HOP_S * sr) as usize;
    let peak = x.iter().fold(0f32, |m, v| m.max(v.abs())).max(1e-6);
    let mut midi: Vec<i32> = Vec::new();
    let mut pos = 0;
    while pos + win <= x.len() {
        let f = &x[pos..pos + win];
        let rms = (f.iter().map(|v| v * v).sum::<f32>() / win as f32).sqrt();
        let m = if rms > 0.02 * peak {
            yin(f, sr).map_or(-1, |(hz, _)| {
                (69.0 + 12.0 * (hz / 440.0).log2()).round() as i32
            })
        } else {
            -1
        };
        midi.push(m);
        pos += hop;
    }
    // median filter (5) to kill single-frame octave glitches
    let sm: Vec<i32> = (0..midi.len())
        .map(|i| {
            let mut w: Vec<i32> = midi[i.saturating_sub(2)..(i + 3).min(midi.len())].to_vec();
            w.sort();
            w[w.len() / 2]
        })
        .collect();
    let mut notes = Vec::new();
    let mut s = 0;
    for i in 1..=sm.len() {
        if i == sm.len() || sm[i] != sm[s] {
            let dur = (i - s) as f32 * HOP_S;
            if (28..=67).contains(&sm[s]) && dur >= 0.06 {
                notes.push(Note {
                    start: s as f32 * HOP_S,
                    dur,
                    midi: sm[s],
                });
            }
            s = i;
        }
    }
    notes
}

fn candidates(m: i32) -> Vec<(usize, i32)> {
    (0..4)
        .filter_map(|s| {
            let f = m - OPEN[s];
            (0..=MAX_FRET).contains(&f).then_some((s, f))
        })
        .collect()
}

fn own_cost(c: (usize, i32)) -> f32 {
    0.1 * c.1 as f32 - if c.1 == 0 { 0.3 } else { 0.0 }
}

fn fret_dp(notes: &[Note]) -> Vec<(usize, i32)> {
    let layers: Vec<Vec<(usize, i32)>> = notes.iter().map(|n| candidates(n.midi)).collect();
    let mut cost: Vec<Vec<f32>> = vec![layers[0].iter().map(|&c| own_cost(c)).collect()];
    let mut back: Vec<Vec<usize>> = vec![vec![0; layers[0].len()]];
    for i in 1..layers.len() {
        let gap = notes[i].start - (notes[i - 1].start + notes[i - 1].dur);
        let relax = if gap > 1.0 { 0.3 } else { 1.0 };
        let (mut cur, mut bp) = (Vec::new(), Vec::new());
        for &c in &layers[i] {
            let mut best = (f32::MAX, 0);
            for (j, &p) in layers[i - 1].iter().enumerate() {
                let jump = if c.1 > 0 && p.1 > 0 {
                    (c.1 - p.1).abs()
                } else {
                    0
                } as f32;
                let big = if jump > 4.0 {
                    (jump - 4.0).powi(2)
                } else {
                    0.0
                };
                let t =
                    cost[i - 1][j] + relax * (jump + 0.5 * (c.0 as f32 - p.0 as f32).abs() + big);
                if t < best.0 {
                    best = (t, j);
                }
            }
            cur.push(best.0 + own_cost(c));
            bp.push(best.1);
        }
        cost.push(cur);
        back.push(bp);
    }
    let last = cost.len() - 1;
    let mut k = (0..cost[last].len())
        .min_by(|&a, &b| cost[last][a].total_cmp(&cost[last][b]))
        .unwrap();
    let mut out = vec![layers[last][k]];
    for i in (1..=last).rev() {
        k = back[i][k];
        out.push(layers[i - 1][k]);
    }
    out.reverse();
    out
}

fn ascii_tab(frets: &[(usize, i32)], per_line: usize) -> String {
    let names = ["E", "A", "D", "G"];
    let mut out = String::new();
    for chunk in frets.chunks(per_line) {
        let mut rows = vec![String::new(); 4];
        for &(s, f) in chunk {
            let w = f.to_string().len();
            for (r, row) in rows.iter_mut().enumerate() {
                row.push_str(&if r == s { f.to_string() } else { "-".repeat(w) });
                row.push('-');
            }
        }
        for r in (0..4).rev() {
            out.push_str(&format!("{}|{}|\n", names[r], rows[r]));
        }
        out.push('\n');
    }
    out
}

fn main() {
    let mut args: Vec<String> = env::args().skip(1).collect();
    if args.first().map(|s| s.as_str()) == Some("serve") {
        args.remove(0);
        if let Err(e) = basstab::server::cli_serve(&args) {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
        return;
    }
    if args.first().map(|s| s.as_str()) == Some("calibrate") {
        args.remove(0);
        if let Err(e) = basstab::calibrate::cli_calibrate(&args) {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
        return;
    }
    if args.first().map(|s| s.as_str()) == Some("tab") {
        args.remove(0);
        if let Err(e) = pipeline::cli_tab(&args) {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
        return;
    }
    if args.first().map(|s| s.as_str()) == Some("validate") {
        args.remove(0);
        if let Err(e) = basstab::validate::cli_validate(&args) {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
        return;
    }
    if args.first().map(|s| s.as_str()) == Some("scrape") {
        args.remove(0);
        if let Err(e) = basstab::scrape::cli_scrape(&args) {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
        return;
    }

    let path = args.first().expect("uso: basstab bass.wav");
    let (x, sr) = read_mono(path);
    let notes = detect_notes(&x, sr);
    if notes.is_empty() {
        eprintln!("sin notas");
        return;
    }
    let frets = fret_dp(&notes);
    println!(
        "{} notas, {:.1}s",
        notes.len(),
        notes.last().map_or(0.0, |n| n.start + n.dur)
    );
    print!("{}", ascii_tab(&frets, 24));
}
