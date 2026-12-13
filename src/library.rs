//! Biblioteca local de tablaturas sobre SQLite (`rusqlite`, SQLite embebido).
//!
//! - [`Library::open`] abre (y crea si hace falta) el archivo `work/library.db`.
//! - [`Library::upsert`] inserta o reemplaza una canción (clave única por
//!   `source_url`; si es `NULL`, se deduplica por `id`).
//! - [`Library::search`], [`Library::get`] y [`Library::count`] para consultar.
//! - [`Library::import_jsonl`] carga un `.jsonl` (o un directorio con `*.jsonl`,
//!   como `work/scraped/`) e inserta cada línea como canción.
//!
//! La tabla `songs` guarda `id, artist, title, instrument, source, source_url,
//! tab_text, tuning, fetched_at`. `fetched_at` es Unix en segundos.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// Ruta por defecto de la base de datos de la biblioteca.
pub const DEFAULT_PATH: &str = "work/library.db";

/// Una canción almacenada en la biblioteca.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Song {
    pub id: String,
    pub artist: String,
    pub title: String,
    pub instrument: Option<String>,
    pub source: Option<String>,
    pub source_url: Option<String>,
    pub tab_text: String,
    pub tuning: Option<String>,
    pub fetched_at: i64,
}

impl Song {
    /// Canción con `fetched_at` a la hora actual.
    pub fn now(
        id: impl Into<String>,
        artist: impl Into<String>,
        title: impl Into<String>,
        tab_text: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            artist: artist.into(),
            title: title.into(),
            instrument: None,
            source: None,
            source_url: None,
            tab_text: tab_text.into(),
            tuning: None,
            fetched_at: now_secs(),
        }
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Conexión a la biblioteca SQLite.
pub struct Library {
    conn: Connection,
}

impl Library {
    /// Abre (o crea) la base de datos en `path`, creando el directorio padre si
    /// no existe, y garantiza el esquema de `songs`.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("no se puede crear {}: {e}", parent.display()))?;
            }
        }
        let conn = Connection::open(path)
            .map_err(|e| format!("no se puede abrir {}: {e}", path.display()))?;
        let library = Self { conn };
        library.init()?;
        Ok(library)
    }

    /// Abre la base de datos en `path`, que puede ser un `PathBuf`.
    pub fn open_path(path: PathBuf) -> Result<Self, String> {
        Self::open(path)
    }

    /// Abre la ruta por defecto [`DEFAULT_PATH`].
    pub fn open_default() -> Result<Self, String> {
        Self::open(DEFAULT_PATH)
    }

    fn init(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS songs (
                    id          TEXT PRIMARY KEY,
                    artist      TEXT NOT NULL,
                    title       TEXT NOT NULL,
                    instrument  TEXT,
                    source      TEXT,
                    source_url  TEXT UNIQUE,
                    tab_text    TEXT NOT NULL,
                    tuning      TEXT,
                    fetched_at  INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_songs_artist_title
                    ON songs(artist, title);",
            )
            .map_err(|e| format!("no se puede crear el esquema: {e}"))
    }

    /// Inserta o reemplaza una canción.
    ///
    /// Si `source_url` colisiona con otra fila, esa fila se reemplaza (aunque
    /// cambie el `id`); si es `NULL`, la deduplicación es por `id`.
    pub fn upsert(&self, song: &Song) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO songs
                    (id, artist, title, instrument, source, source_url, tab_text, tuning, fetched_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    song.id,
                    song.artist,
                    song.title,
                    song.instrument,
                    song.source,
                    song.source_url,
                    song.tab_text,
                    song.tuning,
                    song.fetched_at,
                ],
            )
            .map_err(|e| format!("no se puede guardar '{}': {e}", song.id))?;
        Ok(())
    }

    /// Busca por `artist` o `title` (subcadena, sin distinguir mayúsculas en
    /// ASCII). `q` vacío devuelve todas las canciones.
    pub fn search(&self, q: &str, limit: usize) -> Result<Vec<Song>, String> {
        let needle = format!("%{}%", q.trim());
        let limit = limit.min(1000) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, artist, title, instrument, source, source_url, tab_text, tuning, fetched_at
                 FROM songs
                 WHERE ?1 = '%%' OR artist LIKE ?1 OR title LIKE ?1
                 ORDER BY artist COLLATE NOCASE, title COLLATE NOCASE
                 LIMIT ?2",
            )
            .map_err(|e| format!("consulta inválida: {e}"))?;
        let rows = stmt
            .query_map(params![needle, limit], row_to_song)
            .map_err(|e| format!("no se puede buscar: {e}"))?;
        let mut songs = Vec::new();
        for row in rows {
            songs.push(row.map_err(|e| format!("fila inválida: {e}"))?);
        }
        Ok(songs)
    }

    /// Devuelve la canción con ese `id`, si existe.
    pub fn get(&self, id: &str) -> Result<Option<Song>, String> {
        self.conn
            .query_row(
                "SELECT id, artist, title, instrument, source, source_url, tab_text, tuning, fetched_at
                 FROM songs WHERE id = ?1",
                params![id],
                row_to_song,
            )
            .optional()
            .map_err(|e| format!("no se puede leer '{id}': {e}"))
    }

    /// Número de canciones guardadas.
    pub fn count(&self) -> Result<i64, String> {
        self.conn
            .query_row("SELECT COUNT(*) FROM songs", [], |row| row.get(0))
            .map_err(|e| format!("no se puede contar: {e}"))
    }

    /// Carga canciones desde un archivo JSONL (una canción por línea) o desde un
    /// directorio que contenga `*.jsonl` (p. ej. `work/scraped/`).
    ///
    /// Devuelve el número de canciones insertadas/actualizadas.
    pub fn import_jsonl(&self, path: impl AsRef<Path>) -> Result<usize, String> {
        let path = path.as_ref();
        if path.is_dir() {
            let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
                .map_err(|e| format!("no se puede leer {}: {e}", path.display()))?
                .filter_map(|entry| entry.ok().map(|e| e.path()))
                .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("jsonl"))
                .collect();
            entries.sort();
            let mut total = 0usize;
            for entry in entries {
                total += self.import_jsonl_file(&entry)?;
            }
            return Ok(total);
        }
        self.import_jsonl_file(path)
    }

    fn import_jsonl_file(&self, path: &Path) -> Result<usize, String> {
        let file =
            File::open(path).map_err(|e| format!("no se puede abrir {}: {e}", path.display()))?;
        let reader = BufReader::new(file);
        let mut imported = 0usize;
        for (line_no, line) in reader.lines().enumerate() {
            let line = line.map_err(|e| format!("no se puede leer {}: {e}", path.display()))?;
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let raw: JsonlSong = serde_json::from_str(line).map_err(|e| {
                format!("jsonl inválido en {}:{}: {e}", path.display(), line_no + 1)
            })?;
            if let Some(song) = raw.into_song(line_no as i64) {
                self.upsert(&song)?;
                imported += 1;
            }
        }
        Ok(imported)
    }
}

#[derive(Debug, Deserialize)]
struct JsonlSong {
    id: Option<String>,
    artist: Option<String>,
    title: Option<String>,
    instrument: Option<String>,
    source: Option<String>,
    source_url: Option<String>,
    url: Option<String>,
    tab_text: Option<String>,
    tab: Option<String>,
    text: Option<String>,
    tuning: Option<String>,
    fetched_at: Option<i64>,
}

impl JsonlSong {
    fn into_song(self, fallback: i64) -> Option<Song> {
        let title = self
            .title
            .or_else(|| self.artist.clone())
            .unwrap_or_else(|| "Sin título".to_string());
        let artist = self.artist.unwrap_or_else(|| "Desconocido".to_string());
        let tab_text = self.tab_text.or(self.tab).or(self.text).unwrap_or_default();
        if tab_text.trim().is_empty() && title == "Sin título" && artist == "Desconocido" {
            return None;
        }
        let source_url = self.source_url.or(self.url);
        let id = self.id.unwrap_or_else(|| {
            source_url
                .clone()
                .unwrap_or_else(|| format!("jsonl-{fallback}-{}", simple_id(&artist, &title)))
        });
        Some(Song {
            id,
            artist,
            title,
            instrument: self.instrument,
            source: self.source,
            source_url,
            tab_text,
            tuning: self.tuning,
            fetched_at: self.fetched_at.unwrap_or_else(now_secs),
        })
    }
}

fn simple_id(artist: &str, title: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in artist
        .bytes()
        .chain(std::iter::once(b'|'))
        .chain(title.bytes())
    {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn row_to_song(row: &rusqlite::Row<'_>) -> rusqlite::Result<Song> {
    Ok(Song {
        id: row.get(0)?,
        artist: row.get(1)?,
        title: row.get(2)?,
        instrument: row.get(3)?,
        source: row.get(4)?,
        source_url: row.get(5)?,
        tab_text: row.get(6)?,
        tuning: row.get(7)?,
        fetched_at: row.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("basstab-library-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("library.db")
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "basstab-library-dir-{}-{}",
            std::process::id(),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn song(id: &str, artist: &str, title: &str) -> Song {
        Song::now(id, artist, title, "|--0--|")
    }

    #[test]
    fn abre_crea_y_cuenta() {
        let lib = Library::open(temp_db("cuenta")).unwrap();
        assert_eq!(lib.count().unwrap(), 0);
        lib.upsert(&song("a", "Muse", "Hysteria")).unwrap();
        lib.upsert(&song("b", "RATM", "Killing in the Name"))
            .unwrap();
        assert_eq!(lib.count().unwrap(), 2);
    }

    #[test]
    fn upsert_por_id_reemplaza() {
        let lib = Library::open(temp_db("upsert-id")).unwrap();
        lib.upsert(&song("a", "Muse", "Hysteria")).unwrap();
        let mut updated = song("a", "Muse", "Hysteria (Live)");
        updated.tuning = Some("eadg".into());
        lib.upsert(&updated).unwrap();
        assert_eq!(lib.count().unwrap(), 1);
        let got = lib.get("a").unwrap().unwrap();
        assert_eq!(got.title, "Hysteria (Live)");
        assert_eq!(got.tuning.as_deref(), Some("eadg"));
    }

    #[test]
    fn upsert_por_source_url_reemplaza_fila() {
        let lib = Library::open(temp_db("upsert-url")).unwrap();
        let mut first = song("a", "Muse", "Hysteria");
        first.source_url = Some("https://example.com/hysteria".into());
        lib.upsert(&first).unwrap();

        let mut second = song("b", "Muse", "Hysteria!");
        second.source_url = Some("https://example.com/hysteria".into());
        lib.upsert(&second).unwrap();

        assert_eq!(lib.count().unwrap(), 1);
        let got = lib.get("b").unwrap().unwrap();
        assert_eq!(got.title, "Hysteria!");
        assert!(lib.get("a").unwrap().is_none());
    }

    #[test]
    fn busca_por_artista_y_titulo() {
        let lib = Library::open(temp_db("busca")).unwrap();
        lib.upsert(&song("a", "Muse", "Hysteria")).unwrap();
        lib.upsert(&song("b", "RATM", "Killing in the Name"))
            .unwrap();
        lib.upsert(&song("c", "Tool", "Forty Six & 2")).unwrap();

        assert_eq!(lib.search("muse", 10).unwrap().len(), 1);
        assert_eq!(lib.search("HYSTERIA", 10).unwrap()[0].id, "a");
        assert_eq!(lib.search("in the", 10).unwrap().len(), 1);
        assert_eq!(lib.search("", 10).unwrap().len(), 3);
        assert_eq!(lib.search("", 2).unwrap().len(), 2);
        assert!(lib.search("zzz", 10).unwrap().is_empty());
    }

    #[test]
    fn get_inexistente_es_none() {
        let lib = Library::open(temp_db("get")).unwrap();
        assert!(lib.get("nope").unwrap().is_none());
    }

    #[test]
    fn ruta_por_defecto_es_work_library_db() {
        assert_eq!(DEFAULT_PATH, "work/library.db");
    }

    #[test]
    fn importa_jsonl_y_directorio_scraped() {
        let dir = temp_dir("jsonl");
        let scraped = dir.join("scraped");
        std::fs::create_dir_all(&scraped).unwrap();
        std::fs::write(
            scraped.join("a.jsonl"),
            concat!(
                "{\"id\":\"1\",\"artist\":\"Muse\",\"title\":\"Hysteria\",\"tab_text\":\"G|--|\",\"source_url\":\"https://x/1\"}\n",
                "{\"artist\":\"Tool\",\"title\":\"Schism\",\"tab\":\"D|--|\",\"url\":\"https://x/2\"}\n"
            ),
        )
        .unwrap();
        std::fs::write(
            scraped.join("b.jsonl"),
            "{\"artist\":\"RATM\",\"title\":\"Testify\",\"text\":\"A|--|\"}\n",
        )
        .unwrap();
        std::fs::write(scraped.join("ignore.txt"), "nope").unwrap();

        let lib = Library::open(dir.join("library.db")).unwrap();
        let imported = lib.import_jsonl(&scraped).unwrap();
        assert_eq!(imported, 3);
        assert_eq!(lib.count().unwrap(), 3);
        let muse = lib.search("Muse", 10).unwrap();
        assert_eq!(muse.len(), 1);
        assert_eq!(muse[0].title, "Hysteria");
        let tool = lib.search("Tool", 10).unwrap();
        assert_eq!(tool[0].source_url.as_deref(), Some("https://x/2"));
    }
}
