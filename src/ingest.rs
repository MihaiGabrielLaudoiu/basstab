//! Ingesta de audio a WAV mono a 44,1 kHz (src/ingest.rs).
//!
//! Módulo standalone: `main.rs` no lo declara; los tests lo incluyen con
//! `#[path = "../src/ingest.rs"]`. Solo usa `std` (sin dependencias nuevas).
//!
//! - URL: `yt-dlp -x --audio-format wav --no-playlist` a un temporal,
//!   después `ffmpeg` a la caché (mono, 44.1 kHz).
//! - Archivo local: `ffmpeg` directo a la caché.
//! - Caché por hash del input en `work/cache/<hash>.wav`.
//! - `classify`, `cache_name` y `build_plan` son puros: validan y arman los
//!   comandos sin ejecutarlos ni tocar la red.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Directorio de cachí, relativo a la raíz del proyecto.
pub const CACHE_DIR: &str = "work/cache";

/// Tasa de muestreo exigida en el WAV de salida.
pub const SAMPLE_RATE: &str = "44100";

/// Fuente ya validada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Url(String),
    File(PathBuf),
}

/// Un plan listo para ejecutar, sin efectos secundarios.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub source: Source,
    pub output: PathBuf,
    /// Entrada intermedia para ffmpeg (temporal en URLs; archivo en locales).
    pub input: PathBuf,
    /// Etapas: `yt-dlp` solo en URLs; siempre `ffmpeg` al final.
    pub commands: Vec<CommandSpec>,
}

/// Un `Command` descrito de forma pura, contrastable en tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
}

impl CommandSpec {
    /// Convierte la descripción en un `Command` real, sin ejecutarlo.
    pub fn to_command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args);
        cmd
    }
}

/// Clasifica y valida la entrada. Errores claros, sin pánicos.
///
/// Acepta una URL http/https o un archivo local existente y legible.
pub fn classify(input: &str) -> Result<Source, String> {
    let text = input.trim();
    if text.is_empty() {
        return Err("entrada vacía: pasa una URL http(s) o la ruta a un archivo de audio".into());
    }
    if text.starts_with("http://") || text.starts_with("https://") {
        if text.len() <= text.find("://").map_or(0, |i| i + 3) {
            return Err(format!("URL sin host: '{text}'"));
        }
        return Ok(Source::Url(text.to_string()));
    }
    if text.contains("://") {
        return Err(format!(
            "esquema no soportado en '{text}': solo se aceptan URLs http/https o archivos locales"
        ));
    }
    let path = PathBuf::from(text);
    let meta = fs::metadata(&path).map_err(|e| {
        format!(
            "no se puede leer el archivo '{}': {} (usa una URL http(s) o una ruta existente)",
            path.display(),
            e
        )
    })?;
    if !meta.is_file() {
        return Err(format!("la ruta '{}' no es un archivo", path.display()));
    }
    Ok(Source::File(path))
}

/// Nombre de caché determinista para una entrada: `<hash>.wav`.
pub fn cache_name(input: &str) -> String {
    format!("{}.wav", simple_hash(input.trim().as_bytes()))
}

/// Hash estable (FNV-1a de 64 bits) en hexadecimal, sin dependencias.
fn simple_hash(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

/// Ruta de cachí para una entrada.
pub fn cache_path(input: &str) -> PathBuf {
    Path::new(CACHE_DIR).join(cache_name(input))
}

/// Construye el plan para una fuente ya validada. No ejecuta nada.
pub fn build_plan(source: &Source) -> Plan {
    let key = match source {
        Source::Url(url) => url.clone(),
        Source::File(path) => path.to_string_lossy().into_owned(),
    };
    let output = cache_path(&key);
    match source {
        Source::Url(url) => {
            let temp = output.with_extension("download.wav");
            let download = CommandSpec {
                program: "yt-dlp".into(),
                args: vec![
                    "-x".into(),
                    "--audio-format".into(),
                    "wav".into(),
                    "--no-playlist".into(),
                    "-o".into(),
                    temp.to_string_lossy().into_owned(),
                    url.clone(),
                ],
            };
            Plan {
                source: source.clone(),
                output: output.clone(),
                input: temp.clone(),
                commands: vec![download, ffmpeg_spec(&temp, &output)],
            }
        }
        Source::File(path) => Plan {
            source: source.clone(),
            output: output.clone(),
            input: path.clone(),
            commands: vec![ffmpeg_spec(path, &output)],
        },
    }
}

/// `ffmpeg` a WAV PCM signed 16-bit, mono, 44.1 kHz, sobrescribiendo la salida.
fn ffmpeg_spec(input: &Path, output: &Path) -> CommandSpec {
    CommandSpec {
        program: "ffmpeg".into(),
        args: vec![
            "-y".into(),
            "-hide_banner".into(),
            "-loglevel".into(),
            "error".into(),
            "-i".into(),
            input.to_string_lossy().into_owned(),
            "-vn".into(),
            "-ac".into(),
            "1".into(),
            "-ar".into(),
            SAMPLE_RATE.into(),
            "-c:a".into(),
            "pcm_s16le".into(),
            output.to_string_lossy().into_owned(),
        ],
    }
}

/// Compone los `Command` para una fuente, sin ejecutarlos (API pura).
pub fn build_command(source: &Source) -> Vec<Command> {
    build_plan(source)
        .commands
        .iter()
        .map(CommandSpec::to_command)
        .collect()
}

/// Comprueba que los binarios necesarios están en `$PATH`.
pub fn ensure_tool(name: &str, command: &str) -> Result<(), String> {
    if which(command) {
        Ok(())
    } else {
        Err(format!(
            "falta '{command}' en PATH: instala {name} para usar esta función"
        ))
    }
}

/// Busca un ejecutable en `$PATH` (equivalente mínimo de `which`).
fn which(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

/// Ingesta una URL o archivo local y devuelve la ruta del WAV mono 44.1k en caché.
///
/// No descarga ni convierte nada si el WAV ya existe en caché. Comprueba las
/// herramientas antes de ejecutar para dar errores claros (p. ej. si falta
/// `yt-dlp` o `ffmpeg` en PATH).
pub fn ingest(input: &str) -> Result<PathBuf, String> {
    let source = classify(input)?;
    ensure_tool("ffmpeg", "ffmpeg")?;
    let plan = build_plan(&source);
    if matches!(source, Source::Url(_)) {
        ensure_tool("yt-dlp", "yt-dlp")?;
    }
    if plan.output.is_file() {
        return Ok(plan.output);
    }
    if let Some(parent) = plan.output.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("no se puede crear '{}': {}", parent.display(), e))?;
    }
    for spec in &plan.commands {
        run(spec)?;
    }
    if matches!(source, Source::Url(_)) {
        let _ = fs::remove_file(&plan.input);
    }
    if !plan.output.is_file() {
        return Err(format!(
            "la conversión terminó pero no se creó '{}'",
            plan.output.display()
        ));
    }
    Ok(plan.output)
}

/// Ejecuta un comando y convierte fallos de proceso en mensajes claros.
fn run(spec: &CommandSpec) -> Result<(), String> {
    let status = spec.to_command().status().map_err(|e| {
        format!(
            "no se pudo ejecutar '{}' ({}): {}",
            spec.program,
            spec.args.join(" "),
            e
        )
    })?;
    if !status.success() {
        return Err(format!(
            "'{}' falló con estado {status}: {}",
            spec.program,
            spec.args.join(" ")
        ));
    }
    Ok(())
}
