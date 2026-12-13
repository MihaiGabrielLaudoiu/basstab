# basstab

[English](README.md) | Español

![ci](https://github.com/MihaiGabrielLaudoiu/basstab/actions/workflows/ci.yml/badge.svg)
![Rust](https://img.shields.io/badge/Rust-2021-orange)
![Licencia](https://img.shields.io/badge/licencia-AGPL--3.0-blue)

**basstab** convierte un WAV con el stem de bajo en una **tablatura EADG en ASCII** editable. Es un spike en Rust: sin Python en el camino crítico y con `hound` como única dependencia de audio para leer y escribir WAV.

> Esto es un **spike, no un transcriptor**. En líneas de bajo sintéticas y limpias recupera las notas casi perfectamente; en audio real la salida es un borrador que hay que corregir a mano.

## Por qué

Las tablaturas se leen rápido pero cuestan mucho de escribir a mano. El objetivo es una herramienta local que dé un primer borrador a partir de un stem, con una digitación que un bajista usaría de verdad (no solo la nota más cercana en cada cuerda). Todo corre en CPU, no se envía nada a APIs en la nube, y los pasos pesados (separación de stems) solo se ejecutan si se piden.

## Arquitectura

```mermaid
flowchart LR
    A[WAV con stem de bajo] --> B[Mezcla a mono + diezmado]
    B --> C[Detección de tono YIN]
    C --> D[Filtro de mediana de 5 frames]
    D --> E[Rejilla de onsets y ritmo]
    E --> F[DP de digitación sobre E1 A1 D2 G2]
    F --> G[Pase de dificultad]
    G --> H1[Tab ASCII]
    G --> H2[AlphaTeX / MusicXML / MIDI]
    G --> H3[UI web local con axum]
    S[Demucs bajo demanda] -. opcional .-> A
```

- **Tono**: YIN por frame; la mediana de 5 frames elimina errores de octava de un solo frame.
- **Digitación**: programación dinámica sobre las cuerdas E1 A1 D2 G2, trastes 0–20, con coste por distancia de traste y por saltos de mano, para que la tab sea tocable.
- **Servidor**: `basstab serve` expone una pequeña UI web local.
- **Scraping**: `basstab scrape` lee sitemaps y comprueba `robots.txt` antes de cada petición.

## Uso

```sh
just build                  # cargo build --release
nice -n 19 target/release/basstab bass.wav
just test                   # cargo test --release
just eval                   # comprobación F1 sintética (tests/eval.rs)
just ci                     # fmt + clippy + test
```

Separación de stems opcional, solo bajo demanda:

```sh
scripts/demucs-on-demand.sh <audio> [dir_salida]
```

## Resultados

Salida del binario sobre un riff de bajo sintético de 8 segundos generado con el propio módulo `synth` del proyecto (22 notas):

```text
22 notas, 8.0s
G|--------0-2-0-------4---------0-2-0---------|
D|2-2-2-2-------2-2-0---2-2-2-2-------2-2-0---|
A|------------------------------------------2-|
E|--------------------------------------------|
```

Tests: `cargo test --release` pasa en el árbol publicado (los 5 tests que necesitan HTML de terceros están marcados con `#[ignore]`, ver abajo).

## Decisiones de configuración

- **Pocos recursos por defecto.** Los trabajos pesados van con `nice -n 19` y de uno en uno.
- **Sin secretos ni llamadas a la nube** en el pipeline principal.
- **Scraper educado**: respeta `robots.txt` y descarta rutas prohibidas antes de hacer ninguna petición.
- **Los datos no están en el repo.** Los corpus de tabs y los HTML de terceros quedan fuera (ver `.gitignore`); sus derechos son de sus autores.

## Qué no se incluye

- El corpus de tabs (`bass-tabs/`, `*.jsonl`) y cualquier transcripción sacada de webs de terceros.
- Recursos web de terceros (`web/vendor/`: alphaTab, fuentes, soundfonts). Descárgalos de sus proyectos upstream y revisa su licencia antes de redistribuirlos.
- Notas de desarrollo y documentos de planificación.

## Licencia

Código y documentación: [AGPL-3.0](LICENSE). Las dependencias de terceros mantienen sus propias licencias (ver `Cargo.lock`).
