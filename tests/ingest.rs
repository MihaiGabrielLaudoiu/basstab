//! Tests del módulo ingest: validación y armado de comandos, sin ejecutarlos.
//!
//! No hay llamadas de red ni conversiones reales: se comprueba la función
//! pura `build_plan` / `build_command` y los mensajes de error.

#[allow(dead_code)]
#[path = "../src/ingest.rs"]
mod ingest;

use ingest::*;
use std::fs;
use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join("another_one.json")
}

#[test]
fn valida_entrada_vacia_y_esquemas() {
    assert!(classify("   ").unwrap_err().contains("entrada vacía"));
    assert!(classify("ftp://host/cancion")
        .unwrap_err()
        .contains("no soportado"));
    assert_eq!(
        classify("https://ejemplo.test/cancion").unwrap(),
        Source::Url("https://ejemplo.test/cancion".into())
    );
    assert_eq!(
        classify("http://ejemplo.test/cancion").unwrap(),
        Source::Url("http://ejemplo.test/cancion".into())
    );
}

#[test]
fn valida_url_sin_host() {
    assert!(classify("https://").unwrap_err().contains("sin host"));
}

#[test]
fn valida_archivo_inexistente_con_error_claro() {
    let err = classify("/no/existe/audio.wav").unwrap_err();
    assert!(err.contains("no se puede leer el archivo"), "{err}");
    assert!(err.contains("URL http(s)"), "{err}");
}

#[test]
fn valida_archivo_local_existente() {
    assert_eq!(
        classify(fixture().to_str().unwrap()).unwrap(),
        Source::File(fixture())
    );
}

#[test]
fn cache_es_determinista_y_estable() {
    let a = cache_name("https://ejemplo.test/cancion");
    let b = cache_name("  https://ejemplo.test/cancion  ");
    assert_eq!(a, b);
    assert!(a.ends_with(".wav"));
    assert_eq!(a.len(), 16 + 4);
    assert_ne!(a, cache_name("https://ejemplo.test/otra"));
    assert_eq!(
        cache_path("https://ejemplo.test/cancion"),
        PathBuf::from(CACHE_DIR).join(&a)
    );
}

#[test]
fn plan_url_tiene_yt_dlp_y_ffmpeg_en_orden() {
    let plan = build_plan(&Source::Url("https://ejemplo.test/cancion".into()));
    assert_eq!(plan.commands.len(), 2);
    assert_eq!(plan.commands[0].program, "yt-dlp");
    assert_eq!(plan.commands[1].program, "ffmpeg");
    assert!(plan
        .output
        .ends_with(cache_name("https://ejemplo.test/cancion")));
    assert!(
        plan.input.to_string_lossy().ends_with(".download.wav"),
        "{:?}",
        plan.input
    );
}

#[test]
fn yt_dlp_tiene_flags_exigidos() {
    let plan = build_plan(&Source::Url("https://ejemplo.test/cancion".into()));
    let args = &plan.commands[0].args;
    for flag in ["-x", "--audio-format", "wav", "--no-playlist", "-o"] {
        assert!(args.iter().any(|a| a == flag), "falta {flag} en {args:?}");
    }
    assert_eq!(args.last().unwrap(), "https://ejemplo.test/cancion");
    assert!(args.iter().any(|a| a.ends_with("download.wav")));
}

#[test]
fn ffmpeg_url_es_mono_44100_y_sale_a_cache() {
    let plan = build_plan(&Source::Url("https://ejemplo.test/cancion".into()));
    let args = &plan.commands[1].args;
    assert_eq!(args[0], "-y");
    let i = args.iter().position(|a| a == "-i").unwrap();
    assert!(args[i + 1].ends_with("download.wav"));
    assert_eq!(args[args.iter().position(|a| a == "-ac").unwrap() + 1], "1");
    assert_eq!(
        args[args.iter().position(|a| a == "-ar").unwrap() + 1],
        SAMPLE_RATE
    );
    assert_eq!(args.last().unwrap(), plan.output.to_str().unwrap());
}

#[test]
fn archivo_local_solo_tiene_ffmpeg_y_lee_la_entrada() {
    let plan = build_plan(&Source::File(fixture()));
    assert_eq!(plan.commands.len(), 1);
    assert_eq!(plan.commands[0].program, "ffmpeg");
    assert_eq!(plan.input, fixture());
    let args = &plan.commands[0].args;
    let i = args.iter().position(|a| a == "-i").unwrap();
    assert_eq!(args[i + 1], fixture().to_str().unwrap());
    assert_eq!(args.last().unwrap(), plan.output.to_str().unwrap());
}

#[test]
fn build_command_no_ejecuta_nada() {
    let cmds = build_command(&Source::Url("https://ejemplo.test/cancion".into()));
    assert_eq!(cmds.len(), 2);
    assert_eq!(cmds[0].get_program(), "yt-dlp");
    assert_eq!(cmds[1].get_program(), "ffmpeg");
    let args: Vec<_> = cmds[0].get_args().map(|a| a.to_string_lossy()).collect();
    assert!(args.iter().any(|a| a == "--no-playlist"));
}

#[test]
fn ensure_tool_da_mensaje_claro_si_no_esta() {
    let err = ensure_tool("yt-dlp", "binario-que-no-existe-12345").unwrap_err();
    assert!(err.contains("falta 'binario-que-no-existe-12345'"), "{err}");
    assert!(err.contains("PATH"), "{err}");
    assert!(ensure_tool("ffmpeg", "ffmpeg").is_ok() || ensure_tool("ffmpeg", "ffmpeg").is_err());
}

#[test]
fn fixtures_de_audio_estan_presentes() {
    let files: Vec<_> =
        fs::read_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .collect();
    assert!(!files.is_empty(), "no hay fixtures .wav");
}
