use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use basstab::pipeline;
use basstab::server::{ProcessRequest, Processor, Server};
use serde_json::Value;
use tower::ServiceExt;

fn temp_root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("basstab-server-{}-{}", std::process::id(), tag));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::create_dir_all(root.join("web")).unwrap();
    std::fs::write(root.join("web").join("index.html"), "<html>ok</html>").unwrap();
    root
}

fn sample_tab() -> pipeline::Tab {
    pipeline::Tab {
        notes: vec![
            pipeline::TabNote {
                start: 0.0,
                dur: 0.5,
                midi: 40,
                string: 1,
                fret: 7,
            },
            pipeline::TabNote {
                start: 0.5,
                dur: 0.5,
                midi: 45,
                string: 0,
                fret: 17,
            },
        ],
        bpm: 120.0,
        tuning: pipeline::fretting::Tuning::eadg(),
    }
}

fn ok_processor() -> Processor {
    Arc::new(|_req: &ProcessRequest| Ok(sample_tab()))
}

fn error_processor() -> Processor {
    Arc::new(|_req: &ProcessRequest| Err("separación falló".to_string()))
}

fn server(tag: &str, processor: Processor) -> (Server, PathBuf) {
    let root = temp_root(tag);
    let srv = Server::with_processor(root.join("work"), root.join("web"), processor);
    (srv, root)
}

fn json_request(body: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/jobs")
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap()
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

async fn submit(app: &axum::Router, body: &str) -> (StatusCode, Option<String>) {
    let response = app.clone().oneshot(json_request(body)).await.unwrap();
    let status = response.status();
    if status != StatusCode::OK {
        return (status, None);
    }
    let json = body_json(response).await;
    (status, Some(json["id"].as_str().unwrap().to_string()))
}

async fn wait_for(app: &axum::Router, id: &str, wanted: &str) -> Value {
    for _ in 0..200 {
        let response = app
            .clone()
            .oneshot(get(&format!("/jobs/{id}")))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let json = body_json(response).await;
        if json["status"] == wanted {
            return json;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("el trabajo {id} no llegó a '{wanted}'");
}

#[tokio::test]
async fn cola_admite_un_solo_trabajo() {
    // Sin worker: el trabajo se queda en cola y bloquea al siguiente.
    let (srv, _root) = server("cola", ok_processor());
    let app = srv.router();

    let (status, id) = submit(
        &app,
        r#"{"url":"https://example.com/a","mode":"bass","level":"easy"}"#,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let id = id.unwrap();

    let (status, second) = submit(&app, r#"{"url":"https://example.com/b"}"#).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(second.is_none());

    let view = body_json(
        app.clone()
            .oneshot(get(&format!("/jobs/{id}")))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(view["status"], "queued");
    assert_eq!(view["mode"], "bass");
    assert_eq!(view["level"], "easy");
    assert_eq!(view["source"]["type"], "url");
    assert_eq!(view["source"]["url"], "https://example.com/a");
}

#[tokio::test]
async fn rutas_tab_antes_de_completar_no_sirven_archivos() {
    let (srv, _root) = server("pendiente", ok_processor());
    let app = srv.router();
    let (_, id) = submit(&app, r#"{"url":"https://example.com/a"}"#).await;
    let id = id.unwrap();

    let response = app
        .clone()
        .oneshot(get(&format!("/jobs/{id}/tab.txt")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);

    let response = app.oneshot(get("/jobs/desconocido/tab.txt")).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn worker_completa_y_sirve_los_cuatro_formatos() {
    let (mut srv, root) = server("completo", ok_processor());
    srv.spawn_worker();
    let app = srv.router();

    let (_, id) = submit(
        &app,
        r#"{"url":"https://example.com/a","mode":"melody","level":"normal"}"#,
    )
    .await;
    let id = id.unwrap();
    let view = wait_for(&app, &id, "completed").await;
    assert_eq!(view["mode"], "melody");
    assert!(view["error"].is_null());

    let cases = [
        ("txt", "text/plain; charset=utf-8", "|"),
        ("alphatex", "text/plain; charset=utf-8", "\\tuning"),
        ("mid", "audio/midi", "MThd"),
        (
            "musicxml",
            "application/vnd.recordare.musicxml+xml",
            "<score-partwise",
        ),
    ];
    for (ext, content_type, needle) in cases {
        let response = app
            .clone()
            .oneshot(get(&format!("/jobs/{id}/tab.{ext}")))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "ext {ext}");
        assert_eq!(
            response.headers()["content-type"],
            content_type,
            "content-type {ext}"
        );
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert!(
            String::from_utf8_lossy(&bytes).contains(needle),
            "tab.{ext} no contiene {needle:?}"
        );
    }

    // La segunda exportación existe en el directorio de trabajo del id.
    assert!(root.join("work").join(&id).join("tab.mid").is_file());
}

#[tokio::test]
async fn error_del_procesador_marca_failed() {
    let (mut srv, _root) = server("fallo", error_processor());
    srv.spawn_worker();
    let app = srv.router();

    let (_, id) = submit(&app, r#"{"url":"https://example.com/a","mode":"bass"}"#).await;
    let id = id.unwrap();
    let view = wait_for(&app, &id, "failed").await;
    assert_eq!(view["error"], "separación falló");

    let response = app
        .oneshot(get(&format!("/jobs/{id}/tab.txt")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
}

#[tokio::test]
async fn multipart_sube_archivo_con_modo_y_nivel() {
    let (srv, root) = server("subida", ok_processor());
    let app = srv.router();

    let boundary = "basstab-boundary";
    let body = format!(
        "--{boundary}\r\n\
         Content-Disposition: form-data; name=\"file\"; filename=\"riff.wav\"\r\n\
         Content-Type: audio/wav\r\n\r\n\
         RIFF....WAVE\r\n\
         --{boundary}\r\n\
         Content-Disposition: form-data; name=\"mode\"\r\n\r\n\
         melody\r\n\
         --{boundary}\r\n\
         Content-Disposition: form-data; name=\"level\"\r\n\r\n\
         hard\r\n\
         --{boundary}--\r\n"
    );
    let request = Request::builder()
        .method("POST")
        .uri("/jobs")
        .header(
            "Content-Type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();

    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let json = body_json(response).await;
    let id = json["id"].as_str().unwrap().to_string();

    let view = body_json(app.oneshot(get(&format!("/jobs/{id}"))).await.unwrap()).await;
    assert_eq!(view["status"], "queued");
    assert_eq!(view["source"]["type"], "file");
    assert_eq!(view["source"]["filename"], "riff.wav");
    assert_eq!(view["mode"], "melody");
    assert_eq!(view["level"], "hard");

    let upload = root.join("work").join(&id).join("upload.wav");
    assert!(upload.is_file());
    assert_eq!(std::fs::read(upload).unwrap(), b"RIFF....WAVE");
}

#[tokio::test]
async fn peticiones_invalidas_dan_400() {
    let (srv, _root) = server("malas", ok_processor());
    let app = srv.router();

    let response = app
        .clone()
        .oneshot(json_request(r#"{"mode":"bass"}"#))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .clone()
        .oneshot(json_request("no es json"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let response = app
        .oneshot(json_request(
            r#"{"url":"https://example.com/a","mode":"guitarra"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn sirve_web_estatica() {
    let (srv, _root) = server("estatico", ok_processor());
    let response = srv.router().oneshot(get("/index.html")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&bytes), "<html>ok</html>");
}

#[tokio::test]
async fn modo_y_nivel_por_defecto_son_bass_y_normal() {
    let (srv, _root) = server("defecto", ok_processor());
    let app = srv.router();
    let (_, id) = submit(&app, r#"{"url":"https://example.com/a"}"#).await;
    let view = body_json(
        app.oneshot(get(&format!("/jobs/{}", id.unwrap())))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(view["mode"], "bass");
    assert_eq!(view["level"], "normal");
}

#[tokio::test]
async fn biblioteca_busca_y_devuelve_por_id() {
    let (srv, root) = server("biblioteca", ok_processor());
    let db = root.join("work").join("library.db");
    let lib = basstab::library::Library::open(&db).unwrap();
    lib.upsert(&basstab::library::Song::now(
        "a", "Muse", "Hysteria", "|--0--|",
    ))
    .unwrap();
    lib.upsert(&basstab::library::Song::now(
        "b",
        "RATM",
        "Killing in the Name",
        "|--1--|",
    ))
    .unwrap();
    let app = srv.router();

    // Búsqueda por título/artista.
    let response = app.clone().oneshot(get("/library?q=muse")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let json = body_json(response).await;
    let songs = json.as_array().unwrap();
    assert_eq!(songs.len(), 1);
    assert_eq!(songs[0]["id"], "a");
    assert_eq!(songs[0]["artist"], "Muse");

    // Sin `q` devuelve todas.
    let response = app.clone().oneshot(get("/library")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let json = body_json(response).await;
    assert_eq!(json.as_array().unwrap().len(), 2);

    // Detalle por id.
    let response = app.clone().oneshot(get("/library/b")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let json = body_json(response).await;
    assert_eq!(json["artist"], "RATM");
    assert_eq!(json["tab_text"], "|--1--|");

    // Id inexistente.
    let response = app.oneshot(get("/library/zzz")).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}
