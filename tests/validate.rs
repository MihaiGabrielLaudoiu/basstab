use basstab::tabparse;
use basstab::validate;

#[test]
fn lcs_exact_and_tolerant() {
    let a: [i32; 4] = [40, 43, 45, 47];
    let b: [i32; 4] = [40, 44, 45, 50];
    assert_eq!(validate::lcs_len_by(&a, &b, |x, y| x == y), 2);
    assert_eq!(validate::lcs_len_by(&a, &b, |x, y| (x - y).abs() <= 1), 3);
    assert_eq!(
        validate::lcs_len_by(&a, &b, |x, y| x.rem_euclid(12) == y.rem_euclid(12)),
        2
    );
    assert_eq!(validate::lcs_len_by::<i32, _>(&[], &b, |x, y| x == y), 0);
}

#[test]
fn coverage_bounds() {
    assert_eq!(validate::coverage(0, 0), 0.0);
    assert!((validate::coverage(4, 4) - 1.0).abs() < 1e-9);
    assert!((validate::coverage(2, 4) - 0.5).abs() < 1e-9);
}

#[test]
fn transposition_mode_finds_shift() {
    let reference = [28, 33, 38, 43];
    let est = [40, 45, 50, 55]; // +12
    let (off, share) = validate::transposition_mode(&est, &reference);
    assert_eq!(off, 12);
    assert!(share > 0.2, "share={share}");
}

#[test]
fn octave_share_counts_multiples_of_twelve() {
    assert!((validate::octave_share(&[12, -12, 7]) - 2.0 / 3.0).abs() < 1e-9);
    assert_eq!(validate::octave_share(&[]), 0.0);
}

#[test]
fn parse_em_dash_tab() {
    // algunas tabs usan U+2014 en vez de guion.
    let tab = "G\u{2014}\u{2014}\u{2014}\u{2014}5\u{2014}\u{2014}\u{2014}\nD\u{2014}\u{2014}2\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\nA\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\nE\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}\u{2014}";
    let p = tabparse::parse_tab(tab).expect("parse");
    assert_eq!(p.notes.len(), 2);
    assert_eq!(p.notes[0].string, 2); // D2
    assert_eq!(p.notes[0].midi, 40);
    assert_eq!(p.notes[1].string, 3); // G5
    assert_eq!(p.notes[1].midi, 48);
}
