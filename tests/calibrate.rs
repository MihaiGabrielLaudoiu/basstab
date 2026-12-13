use basstab::calibrate;
use basstab::eval::EvalNote;
use basstab::pipeline;

fn n(start: f64, midi: i32) -> EvalNote {
    EvalNote::new(start, midi)
}

#[test]
fn compare_modes_and_alignment() {
    // ref desplazada +0.30 s; est con salto de octava y error de semitono.
    let reference = vec![n(0.30, 40), n(0.60, 43), n(0.90, 45)];
    let est = vec![n(0.00, 52), n(0.30, 44), n(0.60, 45)];
    let rep = calibrate::compare(&est, &reference, 0.150);
    assert!(
        (rep.offset_s - (-0.30)).abs() < 0.02,
        "offset={}",
        rep.offset_s
    );
    assert_eq!(rep.strict.tp, 1);
    assert_eq!(rep.pitch_class.tp, 2); // 52~40 octava, 45 exacto
    assert_eq!(rep.semitone.tp, 2); // 44~43, 45 exacto
    assert!(rep.pitch_class.f1 >= rep.strict.f1);
    assert!(rep.semitone.f1 >= rep.strict.f1);
}

#[test]
fn cents_known_values() {
    assert!(calibrate::cents_of(440.0, 69).abs() < 1e-6);
    let sharp = 440.0 * 2f64.powf(50.0 / 1200.0);
    assert!((calibrate::cents_of(sharp, 69) - 50.0).abs() < 0.5);
    let (mean, abs, cnt) = calibrate::mean_cents_from_freqs(&[(440.0, 69), (sharp, 69)]).unwrap();
    assert!((mean - 25.0).abs() < 0.5 && (abs - 25.0).abs() < 0.5 && cnt == 2);
}

#[test]
fn synth_riff_end_to_end() {
    let (gt, samples, sr) = pipeline::synth_riff_reference_and_samples();
    let reference = pipeline::reference_from_synth(&gt, &pipeline::fretting::Tuning::eadg());
    let rep = calibrate::calibrate_samples(
        &samples,
        sr as f32,
        &reference,
        pipeline::Opts::default(),
        0.150,
    )
    .expect("calibrate");
    calibrate::print_report(&rep);
    assert!(rep.n_est > 0);
    assert!(rep.offset_s.abs() < 0.30, "offset {}", rep.offset_s);
    assert!(rep.strict.f1 >= 0.6, "strict f1 {}", rep.strict.f1);
    assert!(rep.pitch_class.f1 + 1e-9 >= rep.strict.f1);
    assert!(rep.semitone.f1 + 1e-9 >= rep.strict.f1);
    // El synth esta en la rejilla A440: cents pequena.
    let mean = rep.mean_cents.expect("cents medidas");
    assert!(rep.cents_n > 0);
    assert!(mean.abs() < 100.0, "mean cents {mean}");
    assert!(rep.mean_abs_cents.unwrap() < 100.0);
}
