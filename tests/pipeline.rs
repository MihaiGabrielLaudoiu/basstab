use basstab::pipeline;

use std::path::PathBuf;
use std::process::Command;

fn temp_path(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("basstab_pipeline_{}_{}", std::process::id(), name));
    p
}

#[test]
fn end_to_end_synth_riff_another_one() {
    let (gt_notes, samples, sr) = pipeline::synth_riff_reference_and_samples();
    let wav = temp_path("riff.wav");
    let wav_s = wav.to_string_lossy().to_string();
    pipeline::synth::write_wav(&wav_s, &samples, sr).expect("write wav");

    let tab = pipeline::run(
        &wav_s,
        pipeline::Opts {
            level: pipeline::Level::Normal,
            tuning: pipeline::fretting::Tuning::eadg(),
        },
    )
    .expect("pipeline run");

    assert!(!tab.notes.is_empty(), "pipeline produced no notes");
    assert!(
        tab.bpm > 60.0 && tab.bpm < 200.0,
        "unexpected bpm {}",
        tab.bpm
    );

    // Ground truth for evaluation: synth notes mapped to reference positions.
    let reference = pipeline::reference_from_synth(&gt_notes, &tab.tuning);
    let estimated = pipeline::to_eval_estimated(&tab);
    let report = pipeline::eval::evaluate(&estimated, &reference);

    eprintln!(
        "eval: tp={} fp={} fn={} precision={:.3} recall={:.3} f1={:.3}",
        report.tp, report.fp, report.fn_, report.precision, report.recall, report.f1
    );
    assert!(
        report.f1 >= 0.6,
        "F1 too low: {:.3} (tp={}, fp={}, fn={})",
        report.f1,
        report.tp,
        report.fp,
        report.fn_
    );

    // Also verify export paths work on the produced tab.
    let txt = temp_path("riff.txt");
    let mid = temp_path("riff.mid");
    let xml = temp_path("riff.musicxml");
    let at = temp_path("riff.alphatex");
    let cli_txt = temp_path("cli.txt");
    pipeline::write_output(&tab, txt.to_str().unwrap()).expect("txt");
    pipeline::write_output(&tab, mid.to_str().unwrap()).expect("mid");
    pipeline::write_output(&tab, xml.to_str().unwrap()).expect("xml");
    pipeline::write_output(&tab, at.to_str().unwrap()).expect("alphatex");

    let cli = Command::new(env!("CARGO_BIN_EXE_basstab"))
        .args([
            "tab",
            &wav_s,
            "--level",
            "normal",
            "--out",
            cli_txt.to_str().unwrap(),
        ])
        .output()
        .expect("run CLI");
    assert!(
        cli.status.success(),
        "CLI failed: {}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let legacy = Command::new(env!("CARGO_BIN_EXE_basstab"))
        .arg(&wav_s)
        .output()
        .expect("run legacy CLI");
    assert!(
        legacy.status.success() && String::from_utf8_lossy(&legacy.stdout).contains('|'),
        "legacy invocation changed: stdout={}, stderr={}",
        String::from_utf8_lossy(&legacy.stdout),
        String::from_utf8_lossy(&legacy.stderr)
    );

    let txt_s = std::fs::read_to_string(&txt).expect("read txt");
    assert!(txt_s.contains("|"), "ascii tab missing strings");
    assert!(
        std::fs::read_to_string(&cli_txt)
            .expect("read CLI tab")
            .contains("|"),
        "CLI ascii tab missing strings"
    );
    assert!(mid.metadata().expect("mid meta").len() > 16);
    let xml_s = std::fs::read_to_string(&xml).expect("read xml");
    assert!(xml_s.contains("<score-partwise"));
    assert!(xml_s.contains("<fret>"));
    let at_s = std::fs::read_to_string(&at).expect("read alphatex");
    assert!(at_s.contains("\\tuning"));

    let _ = std::fs::remove_file(wav);
    let _ = std::fs::remove_file(txt);
    let _ = std::fs::remove_file(mid);
    let _ = std::fs::remove_file(xml);
    let _ = std::fs::remove_file(at);
    let _ = std::fs::remove_file(cli_txt);
}
