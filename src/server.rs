//! Servidor HTTP local (axum + tokio) para generar tablaturas.
//!
//! - `POST /jobs`: URL o archivo subido + modo (`bass`/`melody`) + nivel.
//! - `GET /jobs/{id}`: estado del trabajo.
//! - `GET /jobs/{id}/tab.{txt,alphatex,mid,musicxml}`: resultados.
//! - `GET /library?q=&limit=`: búsqueda en la biblioteca local.
//! - `GET /library/{id}`: canción guardada por id.
//! - Resto de rutas: `web/` estático (visor alphaTab).
//!
//! Cada trabajo se procesa en un `spawn_blocking` (ingest -> separate si el
//! modo es `bass` -> `pipeline::run`) y la cola admite un único trabajo
//! activo: mientras haya uno en cola o en proceso, se responde 503.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::{FromRequest, Multipart, Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get, post};
use axum::Router;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tower_http::services::ServeDir;

use crate::{ingest, library, pipeline, separate};

/// Dirección por defecto de `basstab serve`.
pub const DEFAULT_ADDR: &str = "127.0.0.1:8000";

/// Modo de transcripción pedido por el cliente.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Separa el stem de bajo con demucs (solo bajo demanda) y transcribe.
    Bass,
    /// Usa el audio tal cual, sin separar (melodía).
    Melody,
}

impl Mode {
    fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "bass" | "bajo" => Ok(Self::Bass),
            "melody" | "melodia" | "melodía" => Ok(Self::Melody),
            other => Err(format!("modo desconocido: '{other}' (usa bass|melody)")),
        }
    }
}

/// Nivel de dificultad pedido por el cliente.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Easy,
    Normal,
    Hard,
}

impl Level {
    fn parse(text: &str) -> Result<Self, String> {
        match text.trim().to_ascii_lowercase().as_str() {
            "easy" => Ok(Self::Easy),
            "normal" => Ok(Self::Normal),
            "hard" => Ok(Self::Hard),
            other => Err(format!(
                "nivel desconocido: '{other}' (usa easy|normal|hard)"
            )),
        }
    }

    fn to_pipeline(self) -> pipeline::Level {
        match self {
            Self::Easy => pipeline::Level::Easy,
            Self::Normal => pipeline::Level::Normal,
            Self::Hard => pipeline::Level::Hard,
        }
    }
}

/// Origen de un trabajo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum JobSource {
    Url { url: String },
    File { filename: String },
}

/// Estado de un trabajo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Processing,
    Completed,
    Failed,
}

#[derive(Clone, Debug)]
struct Job {
    id: String,
    status: JobStatus,
    source: JobSource,
    mode: Mode,
    level: Level,
    created_at: u64,
    started_at: Option<u64>,
    completed_at: Option<u64>,
    error: Option<String>,
    upload: Option<PathBuf>,
}

/// Datos que recibe el procesador de un trabajo.
#[derive(Clone, Debug)]
pub struct ProcessRequest {
    pub source: JobSource,
    pub mode: Mode,
    pub level: Level,
    /// Archivo subido ya guardado en disco (solo `JobSource::File`).
    pub upload: Option<PathBuf>,
    pub work_dir: PathBuf,
}

/// Función de procesamiento inyectable (los tests usan un mock).
///
/// Recibe el trabajo y devuelve la tablatura; el servidor se encarga de
/// escribir las cuatro exportaciones en `work_dir`.
pub type Processor = Arc<dyn Fn(&ProcessRequest) -> Result<pipeline::Tab, String> + Send + Sync>;

#[derive(Clone)]
struct AppState {
    jobs: Arc<Mutex<HashMap<String, Job>>>,
    tx: mpsc::Sender<String>,
    work_dir: PathBuf,
    web_dir: PathBuf,
    process: Processor,
    library: Arc<Mutex<library::Library>>,
}

/// Servidor listo para servir o testear.
pub struct Server {
    state: AppState,
    rx: Option<mpsc::Receiver<String>>,
}

impl Server {
    /// Servidor con el procesador real (ingest + demucs bajo demanda + pipeline).
    pub fn new(work_dir: PathBuf, web_dir: PathBuf) -> Self {
        Self::with_processor(work_dir, web_dir, default_processor())
    }

    /// Servidor con un procesador inyectado (tests sin procesos externos).
    pub fn with_processor(work_dir: PathBuf, web_dir: PathBuf, process: Processor) -> Self {
        let (tx, rx) = mpsc::channel(1);
        let db_path = work_dir.join("library.db");
        let library = library::Library::open(&db_path)
            .unwrap_or_else(|_| library::Library::open(":memory:").expect("sqlite in-memory"));
        let state = AppState {
            jobs: Arc::new(Mutex::new(HashMap::new())),
            tx,
            work_dir,
            web_dir,
            process,
            library: Arc::new(Mutex::new(library)),
        };
        Self {
            state,
            rx: Some(rx),
        }
    }

    /// Router axum con el estado. Sin worker hasta llamar a [`Server::spawn_worker`].
    pub fn router(&self) -> Router {
        router(self.state.clone())
    }

    /// Arranca el worker que consume la cola (un trabajo a la vez).
    pub fn spawn_worker(&mut self) {
        if let Some(rx) = self.rx.take() {
            spawn_worker(self.state.clone(), rx);
        }
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Procesador real: ingesta, separación opcional y pipeline completo.
pub fn default_processor() -> Processor {
    Arc::new(|req: &ProcessRequest| {
        let wav = match &req.source {
            JobSource::Url { url } => ingest::ingest(url)?,
            JobSource::File { .. } => {
                let upload = req
                    .upload
                    .as_ref()
                    .ok_or_else(|| "falta el archivo subido".to_string())?;
                ingest::ingest(upload.to_string_lossy().as_ref())?
            }
        };
        // Demucs solo si se pide explícitamente el modo bajo.
        let audio = match req.mode {
            Mode::Bass => separate::separate(wav.to_string_lossy().as_ref())?,
            Mode::Melody => wav,
        };
        pipeline::run(
            audio.to_string_lossy().as_ref(),
            pipeline::Opts {
                level: req.level.to_pipeline(),
                tuning: pipeline::fretting::Tuning::eadg(),
            },
        )
    })
}

fn router(state: AppState) -> Router {
    let web = ServeDir::new(state.web_dir.clone()).append_index_html_on_directories(true);
    Router::new()
        .route("/jobs", post(create_job))
        .route("/jobs/:id", get(get_job))
        .route("/jobs/:id/tab.txt", get(tab_txt))
        .route("/jobs/:id/tab.alphatex", get(tab_alphatex))
        .route("/jobs/:id/tab.mid", get(tab_mid))
        .route("/jobs/:id/tab.musicxml", get(tab_musicxml))
        .route("/library", get(library_search))
        .route("/library/:id", get(library_song))
        .fallback_service(web)
        .layer(axum::extract::DefaultBodyLimit::max(200 * 1024 * 1024))
        .with_state(state)
}

#[derive(Deserialize)]
struct CreateJson {
    url: Option<String>,
    mode: Option<Mode>,
    level: Option<Level>,
}

#[derive(Serialize)]
struct CreateResponse {
    id: String,
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

#[derive(Serialize)]
struct JobView {
    id: String,
    status: JobStatus,
    source: JobSource,
    mode: Mode,
    level: Level,
    created_at: u64,
    started_at: Option<u64>,
    completed_at: Option<u64>,
    error: Option<String>,
}

impl From<&Job> for JobView {
    fn from(job: &Job) -> Self {
        Self {
            id: job.id.clone(),
            status: job.status,
            source: job.source.clone(),
            mode: job.mode,
            level: job.level,
            created_at: job.created_at,
            started_at: job.started_at,
            completed_at: job.completed_at,
            error: job.error.clone(),
        }
    }
}

fn api_error(status: StatusCode, message: impl Into<String>) -> Response {
    (
        status,
        Json(ErrorBody {
            error: message.into(),
        }),
    )
        .into_response()
}

struct Upload {
    filename: String,
    bytes: Bytes,
}

async fn create_job(State(state): State<AppState>, req: Request) -> Response {
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let parsed = if content_type.starts_with("multipart/form-data") {
        match parse_multipart(req, &state).await {
            Ok(request) => request,
            Err(response) => return response,
        }
    } else {
        match parse_json(req).await {
            Ok(request) => request,
            Err(response) => return response,
        }
    };

    let (source, upload) = match parsed.upload {
        Some(upload) => (
            JobSource::File {
                filename: upload.filename.clone(),
            },
            Some(upload),
        ),
        None => match parsed.url {
            Some(url) => (JobSource::Url { url }, None),
            None => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "falta 'url' o un archivo subido (campo 'file')",
                )
            }
        },
    };

    enqueue(&state, source, parsed.mode, parsed.level, upload).await
}

struct ParsedRequest {
    url: Option<String>,
    upload: Option<Upload>,
    mode: Mode,
    level: Level,
}

async fn parse_json(req: Request) -> Result<ParsedRequest, Response> {
    let body = axum::body::to_bytes(req.into_body(), 1024 * 1024)
        .await
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("cuerpo inválido: {e}")))?;
    let json: CreateJson = serde_json::from_slice(&body)
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("json inválido: {e}")))?;
    let url = json
        .url
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty());
    Ok(ParsedRequest {
        url,
        upload: None,
        mode: json.mode.unwrap_or(Mode::Bass),
        level: json.level.unwrap_or(Level::Normal),
    })
}

async fn parse_multipart(req: Request, state: &AppState) -> Result<ParsedRequest, Response> {
    let mut form = Multipart::from_request(req, state)
        .await
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("multipart inválido: {e}")))?;
    let mut url = None;
    let mut upload = None;
    let mut mode = Mode::Bass;
    let mut level = Level::Normal;
    while let Some(field) = form
        .next_field()
        .await
        .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("campo inválido: {e}")))?
    {
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "file" | "audio" => {
                let filename = field
                    .file_name()
                    .map(|n| n.to_string())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "upload".to_string());
                let bytes = field
                    .bytes()
                    .await
                    .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("archivo: {e}")))?;
                if !bytes.is_empty() {
                    upload = Some(Upload { filename, bytes });
                }
            }
            "url" => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("url: {e}")))?;
                let text = text.trim().to_string();
                if !text.is_empty() {
                    url = Some(text);
                }
            }
            "mode" => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("mode: {e}")))?;
                mode = Mode::parse(&text).map_err(|e| api_error(StatusCode::BAD_REQUEST, e))?;
            }
            "level" => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| api_error(StatusCode::BAD_REQUEST, format!("level: {e}")))?;
                level = Level::parse(&text).map_err(|e| api_error(StatusCode::BAD_REQUEST, e))?;
            }
            _ => {}
        }
    }
    if upload.is_some() && url.is_some() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "usa una URL o un archivo, no ambos",
        ));
    }
    Ok(ParsedRequest {
        url,
        upload,
        mode,
        level,
    })
}

fn has_active_job(jobs: &HashMap<String, Job>) -> bool {
    jobs.values()
        .any(|job| matches!(job.status, JobStatus::Queued | JobStatus::Processing))
}

async fn enqueue(
    state: &AppState,
    source: JobSource,
    mode: Mode,
    level: Level,
    upload: Option<Upload>,
) -> Response {
    let id = uuid::Uuid::new_v4().to_string();
    let work_dir = state.work_dir.join(&id);
    let upload_path = upload.as_ref().map(|up| {
        let ext = safe_extension(&up.filename);
        work_dir.join(format!("upload.{ext}"))
    });

    {
        let mut jobs = state.jobs.lock().unwrap();
        if has_active_job(&jobs) {
            return api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "ya hay un trabajo en cola; espera a que termine",
            );
        }
        jobs.insert(
            id.clone(),
            Job {
                id: id.clone(),
                status: JobStatus::Queued,
                source,
                mode,
                level,
                created_at: now_secs(),
                started_at: None,
                completed_at: None,
                error: None,
                upload: upload_path.clone(),
            },
        );
    }

    if let (Some(upload), Some(path)) = (upload, upload_path) {
        let saved =
            std::fs::create_dir_all(&work_dir).and_then(|()| std::fs::write(&path, &upload.bytes));
        if let Err(e) = saved {
            let message = format!("no se pudo guardar el archivo: {e}");
            finish(state, &id, Err(message.clone()));
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, message);
        }
    }

    if state.tx.send(id.clone()).await.is_err() {
        finish(state, &id, Err("el worker no está disponible".into()));
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "el worker no está disponible",
        );
    }

    (StatusCode::OK, Json(CreateResponse { id })).into_response()
}

fn safe_extension(filename: &str) -> String {
    Path::new(filename)
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .filter(|ext| {
            !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .unwrap_or_else(|| "bin".to_string())
}

async fn get_job(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    let jobs = state.jobs.lock().unwrap();
    match jobs.get(&id) {
        Some(job) => Json(JobView::from(job)).into_response(),
        None => api_error(StatusCode::NOT_FOUND, format!("trabajo desconocido: {id}")),
    }
}

async fn tab_txt(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    tab_file(&state, &id, "txt").await
}

async fn tab_alphatex(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    tab_file(&state, &id, "alphatex").await
}

async fn tab_mid(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    tab_file(&state, &id, "mid").await
}

async fn tab_musicxml(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    tab_file(&state, &id, "musicxml").await
}

async fn tab_file(state: &AppState, id: &str, ext: &str) -> Response {
    {
        let jobs = state.jobs.lock().unwrap();
        match jobs.get(id) {
            Some(job) if job.status == JobStatus::Completed => {}
            Some(_) => return api_error(StatusCode::CONFLICT, "el trabajo aún no está completado"),
            None => return api_error(StatusCode::NOT_FOUND, format!("trabajo desconocido: {id}")),
        }
    }

    let path = state.work_dir.join(id).join(format!("tab.{ext}"));
    let bytes = match tokio::fs::read(&path).await {
        Ok(bytes) => bytes,
        Err(e) => {
            return api_error(
                StatusCode::NOT_FOUND,
                format!("no se encontró tab.{ext}: {e}"),
            )
        }
    };

    let content_type = match ext {
        "mid" => "audio/midi",
        "musicxml" => "application/vnd.recordare.musicxml+xml",
        _ => "text/plain; charset=utf-8",
    };

    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    if let Ok(value) =
        HeaderValue::from_str(&format!("attachment; filename=\"basstab-{id}.{ext}\""))
    {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    (headers, bytes).into_response()
}

#[derive(Deserialize)]
struct LibraryQuery {
    q: Option<String>,
    limit: Option<usize>,
}

async fn library_search(
    State(state): State<AppState>,
    Query(params): Query<LibraryQuery>,
) -> Response {
    let q = params.q.unwrap_or_default();
    let limit = params.limit.unwrap_or(50);
    let lib = state.library.clone();
    let result = tokio::task::spawn_blocking(move || {
        let guard = lib.lock().unwrap();
        guard.search(&q, limit)
    })
    .await;
    match result {
        Ok(Ok(songs)) => Json(songs).into_response(),
        Ok(Err(e)) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("búsqueda abortada: {e}"),
        ),
    }
}

async fn library_song(State(state): State<AppState>, AxumPath(id): AxumPath<String>) -> Response {
    let lib = state.library.clone();
    let id_for_query = id.clone();
    let result = tokio::task::spawn_blocking(move || {
        let guard = lib.lock().unwrap();
        guard.get(&id_for_query)
    })
    .await;
    match result {
        Ok(Ok(Some(song))) => Json(song).into_response(),
        Ok(Ok(None)) => api_error(StatusCode::NOT_FOUND, format!("canción desconocida: {id}")),
        Ok(Err(e)) => api_error(StatusCode::INTERNAL_SERVER_ERROR, e),
        Err(e) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("consulta abortada: {e}"),
        ),
    }
}

fn spawn_worker(state: AppState, mut rx: mpsc::Receiver<String>) {
    tokio::spawn(async move {
        while let Some(id) = rx.recv().await {
            let worker_state = state.clone();
            let worker_id = id.clone();
            let joined =
                tokio::task::spawn_blocking(move || process_job(&worker_state, &worker_id)).await;
            if joined.is_err() {
                finish(&state, &id, Err("el procesamiento se abortó".into()));
            }
        }
    });
}

fn process_job(state: &AppState, id: &str) {
    let request = {
        let mut jobs = state.jobs.lock().unwrap();
        let Some(job) = jobs.get_mut(id) else {
            return;
        };
        job.status = JobStatus::Processing;
        job.started_at = Some(now_secs());
        ProcessRequest {
            source: job.source.clone(),
            mode: job.mode,
            level: job.level,
            upload: job.upload.clone(),
            work_dir: state.work_dir.join(id),
        }
    };

    let result = (state.process)(&request).and_then(|tab| export_all(&tab, &request.work_dir));
    finish(state, id, result);
}

fn export_all(tab: &pipeline::Tab, work_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(work_dir)
        .map_err(|e| format!("no se puede crear el directorio: {e}"))?;
    for ext in ["txt", "alphatex", "mid", "musicxml"] {
        let path = work_dir.join(format!("tab.{ext}"));
        pipeline::write_output(tab, path.to_string_lossy().as_ref())?;
    }
    Ok(())
}

fn finish(state: &AppState, id: &str, result: Result<(), String>) {
    let mut jobs = state.jobs.lock().unwrap();
    if let Some(job) = jobs.get_mut(id) {
        job.completed_at = Some(now_secs());
        match result {
            Ok(()) => {
                job.status = JobStatus::Completed;
                job.error = None;
            }
            Err(error) => {
                job.status = JobStatus::Failed;
                job.error = Some(error);
            }
        }
    }
}

/// Arranca el servidor y bloquea hasta que se detiene.
pub async fn serve(addr: SocketAddr, web_dir: PathBuf, work_dir: PathBuf) -> Result<(), String> {
    let mut server = Server::new(work_dir, web_dir);
    server.spawn_worker();
    let app = server.router();
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .map_err(|e| format!("no se puede escuchar en {addr}: {e}"))?;
    let local = listener
        .local_addr()
        .map_err(|e| format!("dirección: {e}"))?;
    println!("basstab serve en http://{local}");
    axum::serve(listener, app)
        .await
        .map_err(|e| format!("servidor: {e}"))
}

/// Entrada del subcomando `basstab serve`.
pub fn cli_serve(args: &[String]) -> Result<(), String> {
    let mut host = "127.0.0.1".to_string();
    let mut port: u16 = 8000;
    let mut web_dir = PathBuf::from("web");
    let mut work_dir = PathBuf::from("work");

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--host" => {
                i += 1;
                host = args.get(i).ok_or("--host requiere una dirección")?.clone();
            }
            "--port" => {
                i += 1;
                let value = args.get(i).ok_or("--port requiere un número")?;
                port = value
                    .parse()
                    .map_err(|_| format!("puerto inválido: {value}"))?;
            }
            "--web" => {
                i += 1;
                web_dir = PathBuf::from(args.get(i).ok_or("--web requiere una ruta")?);
            }
            "--work" => {
                i += 1;
                work_dir = PathBuf::from(args.get(i).ok_or("--work requiere una ruta")?);
            }
            "-h" | "--help" => {
                println!(
                    "uso: basstab serve [--host 127.0.0.1] [--port 8000] [--web web] [--work work]"
                );
                return Ok(());
            }
            flag => return Err(format!("flag desconocido: {flag}")),
        }
        i += 1;
    }

    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .map_err(|_| format!("dirección inválida: {host}:{port}"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("tokio: {e}"))?;
    runtime.block_on(serve(addr, web_dir, work_dir))
}
