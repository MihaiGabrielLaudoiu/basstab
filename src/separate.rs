//! Separación de bajo vía demucs, solo bajo demanda.
//!
//! `separate(wav)` ejecuta `scripts/demucs-on-demand.sh` y devuelve la
//! ruta de `bass.wav` (en el directorio del wav). El script serializa los
//! trabajos con `flock`, cachea por hash del wav y no deja procesos demucs
//! al terminar.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Ruta del wrapper `scripts/demucs-on-demand.sh`.
pub fn script_path() -> PathBuf {
    if let Some(p) = std::env::var_os("BASESTAB_DEMCS_SCRIPT") {
        return PathBuf::from(p);
    }
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scripts/demucs-on-demand.sh"
    ))
}

/// Ruta de salida `bass.wav` para el wav dado.
pub fn bass_path(wav: &Path) -> PathBuf {
    let mut p = wav.to_path_buf();
    p.set_file_name("bass.wav");
    p
}

/// Ejecuta `separate(wav) -> bass.wav`.
pub fn separate(wav: &str) -> Result<PathBuf, String> {
    let wav_path = Path::new(wav);
    if !wav_path.is_file() {
        return Err(format!("wav no existe: {wav}"));
    }
    let script = script_path();
    let status = Command::new(&script)
        .arg(wav)
        .status()
        .map_err(|e| format!("no se pudo ejecutar {}: {e}", script.display()))?;
    if !status.success() {
        return Err(format!("demucs-on-demand falló para {wav}"));
    }
    let out = bass_path(wav_path);
    if !out.is_file() {
        return Err(format!("bass.wav no se generó en {}", out.display()));
    }
    Ok(out)
}
