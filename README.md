# basstab

English | [Español](README.es.md)

![ci](https://github.com/MihaiGabrielLaudoiu/basstab/actions/workflows/ci.yml/badge.svg)
![Rust](https://img.shields.io/badge/Rust-2021-orange)
![License](https://img.shields.io/badge/license-AGPL--3.0-blue)

**basstab** turns a bass-stem WAV into an editable **EADG ASCII tab**. It is a Rust spike: no Python in the hot path, and the only audio dependency is `hound` for WAV I/O.

> This is a **spike, not a transcriber**. On clean synthetic bass lines the pipeline recovers the notes almost perfectly; on real audio the output is a draft to correct by hand.

## Why

Bass tabs are fast to read but slow to write by hand. The goal is a local tool that gives a first draft from a stem, with a fret assignment that a player would actually use (not just the nearest note per string). Everything runs on the CPU, nothing is sent to a cloud API, and the heavy steps (stem separation) only run when asked.

## Architecture

```mermaid
flowchart LR
    A[WAV bass stem] --> B[Mono mix + decimation]
    B --> C[YIN pitch detection]
    C --> D[Median filter over 5 frames]
    D --> E[Onset / rhythm grid]
    E --> F[DP fretting on E1 A1 D2 G2]
    F --> G[Difficulty pass]
    G --> H1[ASCII tab]
    G --> H2[AlphaTeX / MusicXML / MIDI]
    G --> H3[Local web UI via axum]
    S[Demucs on demand] -. optional .-> A
```

- **Pitch**: YIN per frame; the 5-frame median removes single-frame octave errors.
- **Fretting**: dynamic programming over strings E1 A1 D2 G2, frets 0–20, with a cost for fret distance and for hand jumps, so the tab stays playable.
- **Server**: `basstab serve` exposes a small local web UI (axum).
- **Scraping**: `basstab scrape` reads sitemaps and checks `robots.txt` before each request.

## Usage

```sh
just build                  # cargo build --release
nice -n 19 target/release/basstab bass.wav
just test                   # cargo test --release
just eval                   # synthetic F1 check (tests/eval.rs)
just ci                     # fmt + clippy + test
```

Optional stem separation, run only on demand:

```sh
scripts/demucs-on-demand.sh <audio> [out_dir]
```

## Results

Output of the released binary on a synthetic 8-second bass riff generated with the project's own synth module (22 notes):

```text
22 notas, 8.0s
G|--------0-2-0-------4---------0-2-0---------|
D|2-2-2-2-------2-2-0---2-2-2-2-------2-2-0---|
A|------------------------------------------2-|
E|--------------------------------------------|
```

Tests: `cargo test --release` passes on the published tree (the 5 tests that need third-party HTML fixtures are marked `#[ignore]`, see below).

## Configuration decisions

- **Low-resource by default.** Heavy jobs run with `nice -n 19` and one at a time.
- **No secrets, no cloud calls** in the core pipeline.
- **Scraper is polite**: it respects `robots.txt` and rejects disallowed paths before any request.
- **Data is not in the repo.** Tab corpora and third-party HTML fixtures are excluded (see `.gitignore`); their copyright belongs to their authors.

## What is not included

- The tab corpus (`bass-tabs/`, `*.jsonl`) and any transcription collected from third-party sites.
- Third-party web assets (`web/vendor/`: alphaTab, fonts, soundfonts). Fetch them from their upstream projects and check their licenses before redistributing.
- Development notes and planning documents.

## License

Code and documentation: [AGPL-3.0](LICENSE). Third-party dependencies keep their own licenses (see `Cargo.lock`).
