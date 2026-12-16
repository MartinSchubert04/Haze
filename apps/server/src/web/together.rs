//! Escuchar juntos (`haze_core::together`): la sala y el audio, en su propio puerto.
//!
//! - `GET /together/health`              que es una sala de Haze
//! - `GET /together/state?member=&name=&since=`
//!                                       la sala; con `since`, espera hasta que cambie
//!                                       (o `WAIT_MS`). Preguntar es tambien estar
//! - `POST /together/act`                una orden (`together::Request`). 409 si el tema
//!                                       ya lo cambio otro; igual devuelve la sala
//! - `GET /together/audio/{clave}`       el archivo tal cual, con Range: de la musica o
//!                                       el subido, aunque se este subiendo todavia
//! - `GET /together/cover/{clave}?s=`    la tapa
//! - `PUT /together/upload/{clave}?size=&ext=`
//!                                       el que puso un tema que el server no tiene lo
//!                                       sube aca (`DATA_DIR/together`, fuera de la musica)
//!
//! Lo subido es temporal: se borra cuando la sala queda vacia (y al arrancar).

use std::collections::HashMap;
use std::io::SeekFrom;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Path, Query, Request as HttpRequest, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures_util::StreamExt;
use haze_core::together::{Act, Member, Request, Room, Track, GONE_MS, WAIT_MS};
use haze_core::userdata::now_ms;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::watch;
use tower::ServiceExt;
use tower_http::services::ServeFile;
use tracing::{error, info, warn};

use super::{audio_mime, cover_of, parse_range, Shared, MAX_UPLOAD};

/// Un archivo subiendose: los que escuchan lo leen a medida que llega.
struct Upload {
    part: PathBuf,
    ext: String,
    size: u64,
    /// Bytes ya escritos; `u64::MAX` si se corto.
    written: watch::Sender<u64>,
}

pub struct Hub {
    dir: PathBuf,
    room: Mutex<Inner>,
    changed: watch::Sender<u64>,
    uploads: Mutex<HashMap<u64, std::sync::Arc<Upload>>>,
    /// Los ya subidos: clave → archivo.
    files: Mutex<HashMap<u64, PathBuf>>,
}

#[derive(Default)]
struct Inner {
    room: Room,
    /// Cuando pregunto cada uno por ultima vez (ms).
    seen: HashMap<String, i64>,
}

impl Hub {
    pub fn new(dir: PathBuf) -> Self {
        // Lo de otra vez ya no sirve.
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        Self {
            dir,
            room: Mutex::new(Inner::default()),
            changed: watch::Sender::new(0),
            uploads: Mutex::new(HashMap::new()),
            files: Mutex::new(HashMap::new()),
        }
    }

    fn snapshot(&self) -> Room {
        let mut room = self.room.lock().unwrap().room.clone();
        room.now = now_ms();
        room
    }

    /// Cambia la sala y avisa a los que esperan.
    fn update<T>(&self, f: impl FnOnce(&mut Inner) -> T) -> T {
        let (out, seq, empty) = {
            let mut inner = self.room.lock().unwrap();
            let before = inner.room.clone();
            let out = f(&mut inner);
            prune(&mut inner, now_ms());
            let empty = inner.room.members.is_empty() && inner.room.track.is_some();
            if empty {
                // Se fueron todos: la proxima vez se arranca de cero.
                let r = &mut inner.room;
                *r = Room { seq: r.seq, version: r.version + 1, next: r.next, previous: r.previous, ..Default::default() };
            }
            if inner.room != before {
                inner.room.seq += 1;
            }
            (out, inner.room.seq, empty)
        };
        if empty {
            self.clear_files();
        }
        self.changed.send_if_modified(|s| {
            let changed = *s != seq;
            *s = seq;
            changed
        });
        out
    }

    fn clear_files(&self) {
        let files: Vec<PathBuf> = self.files.lock().unwrap().drain().map(|(_, p)| p).collect();
        for f in files {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// Saca a los que hace rato que no preguntan.
fn prune(inner: &mut Inner, now: i64) {
    inner.seen.retain(|_, at| now - *at < GONE_MS);
    let seen = &inner.seen;
    inner.room.members.retain(|m| seen.contains_key(&m.id));
}

fn touch(inner: &mut Inner, member: &str, name: &str, now: i64) {
    if member.is_empty() {
        return;
    }
    inner.seen.insert(member.to_string(), now);
    let name = if name.trim().is_empty() { "Alguien" } else { name.trim() };
    match inner.room.members.iter_mut().find(|m| m.id == member) {
        Some(m) => {
            if m.name != name {
                m.name = name.to_string();
            }
        }
        None => inner.room.members.push(Member { id: member.to_string(), name: name.to_string() }),
    }
}

/// Aplica una orden. `false` si el tema ya lo habia cambiado otro (ver `Act::Track`).
fn act(room: &mut Room, member: &str, act: Act, now: i64, has_audio: impl Fn(u64) -> bool) -> bool {
    match act {
        Act::Track { track, position, playing, base } => {
            if base.is_some_and(|b| b != room.version) {
                return false;
            }
            room.upload = (track.key != 0 && !has_audio(track.key)).then(|| member.to_string());
            room.track = Some(track);
            room.playing = playing;
            room.position = position.max(0.0);
            room.at = now;
            room.by = member.to_string();
            room.version += 1;
        }
        Act::Playing { playing } => {
            if room.track.is_some() && room.playing != playing {
                room.position = room.position_at(now);
                // Terminado: "play" vuelve a empezar.
                if playing && room.track.as_ref().is_some_and(|t| t.duration() > 0.0 && room.position >= t.duration()) {
                    room.position = 0.0;
                }
                room.at = now;
                room.playing = playing;
                room.version += 1;
            }
        }
        Act::Seek { position } => {
            if room.track.is_some() {
                room.position = position.max(0.0);
                room.at = now;
                room.version += 1;
            }
        }
        Act::Next => room.next += 1,
        Act::Previous => room.previous += 1,
        Act::Leave => {}
    }
    true
}

pub async fn serve(web: Shared, addr: String) {
    let app = Router::new()
        .route("/together/health", get(|| async { Json(serde_json::json!({ "app": "haze-together" })) }))
        .route("/together/state", get(state))
        .route("/together/act", post(act_route))
        .route("/together/audio/{key}", get(audio))
        .route("/together/cover/{key}", get(cover))
        .route("/together/upload/{key}", put(upload).layer(DefaultBodyLimit::max(MAX_UPLOAD as usize)))
        .with_state(web.clone());
    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(e) => return error!("juntos: no pude escuchar en {addr}: {e}"),
    };
    info!("escuchar juntos en http://{addr}");
    // Saca a los que se fueron sin avisar aunque nadie pregunte.
    let w = web.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            w.room.update(|_| ());
        }
    });
    if let Err(e) = axum::serve(listener, app).await {
        error!("se cayo escuchar juntos: {e}");
    }
}

#[derive(Deserialize)]
struct StateQuery {
    #[serde(default)]
    member: String,
    #[serde(default)]
    name: String,
    since: Option<u64>,
}

async fn state(State(web): State<Shared>, Query(q): Query<StateQuery>) -> Response {
    let mut rx = web.room.changed.subscribe();
    let seq = web.room.update(|inner| {
        touch(inner, &q.member, &q.name, now_ms());
        inner.room.seq
    });
    if q.since == Some(seq) {
        let _ = tokio::time::timeout(Duration::from_millis(WAIT_MS), rx.wait_for(|s| *s != seq)).await;
    }
    no_cache(Json(web.room.snapshot()))
}

fn no_cache(body: impl IntoResponse) -> Response {
    ([(header::CACHE_CONTROL, "no-cache")], body).into_response()
}

async fn act_route(State(web): State<Shared>, Json(req): Json<Request>) -> Response {
    let w = web.clone();
    let has_audio = move |key: u64| library_file(&w, key).is_some() || w.room.files.lock().unwrap().contains_key(&key) || w.room.uploads.lock().unwrap().contains_key(&key);
    let leave = req.act == Act::Leave;
    let ok = web.room.update(|inner| {
        let now = now_ms();
        if leave {
            inner.seen.remove(&req.member);
        } else {
            touch(inner, &req.member, &req.name, now);
        }
        act(&mut inner.room, &req.member, req.act, now, has_audio)
    });
    let status = if ok { StatusCode::OK } else { StatusCode::CONFLICT };
    (status, no_cache(Json(web.room.snapshot()))).into_response()
}

/// El archivo de la musica con esa clave.
fn library_file(web: &Shared, key: u64) -> Option<std::sync::Arc<haze_core::library::Song>> {
    web.lib.read().unwrap().library.songs.iter().find(|s| s.file_key() == key).cloned()
}

async fn serve_file(path: &std::path::Path, ext: &str, req: HttpRequest) -> Response {
    let mime: mime::Mime = audio_mime(&format!("x.{ext}")).parse().unwrap_or(mime::APPLICATION_OCTET_STREAM);
    match ServeFile::new_with_mime(path, &mime).oneshot(req).await {
        Ok(r) => r.map(Body::new).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

fn ext_of(path: &std::path::Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

async fn audio(State(web): State<Shared>, Path(key): Path<u64>, req: HttpRequest) -> Response {
    if let Some(song) = library_file(&web, key) {
        let path = PathBuf::from(&song.path);
        let ext = ext_of(&path);
        return serve_file(&path, &ext, req).await;
    }
    let done = web.room.files.lock().unwrap().get(&key).cloned();
    if let Some(path) = done {
        let ext = ext_of(&path);
        return serve_file(&path, &ext, req).await;
    }
    let up = web.room.uploads.lock().unwrap().get(&key).cloned();
    match up {
        Some(up) => growing(up, req.headers()).await,
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Lo que va llegando de un archivo que se esta subiendo. Como se sabe el tamaño, se
/// puede pedir cualquier parte: espera a que llegue.
async fn growing(up: std::sync::Arc<Upload>, headers: &HeaderMap) -> Response {
    let total = up.size;
    if total == 0 {
        return StatusCode::NOT_FOUND.into_response();
    }
    let range = parse_range(headers);
    let (start, end) = match range {
        Some((s, e)) => (s, e.unwrap_or(total - 1).min(total - 1)),
        None => (0, total - 1),
    };
    if start > end {
        return Response::builder()
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{total}"))
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::RANGE_NOT_SATISFIABLE.into_response());
    }
    let file = match tokio::fs::File::open(&up.part).await {
        Ok(f) => f,
        Err(_) => return StatusCode::NOT_FOUND.into_response(),
    };
    let rx = up.written.subscribe();
    let stream = futures_util::stream::try_unfold((file, start, rx, false), move |(mut f, pos, mut rx, sought)| async move {
        if pos > end {
            return Ok::<_, std::io::Error>(None);
        }
        if !sought {
            f.seek(SeekFrom::Start(pos)).await?;
        }
        // Espera a que haya algo nuevo despues de `pos`.
        let avail = loop {
            let w = *rx.borrow_and_update();
            if w == u64::MAX {
                return Err(std::io::Error::other("se corto la subida"));
            }
            if w > pos {
                break w;
            }
            if rx.changed().await.is_err() {
                return Err(std::io::Error::other("se corto la subida"));
            }
        };
        let want = (avail.min(end + 1) - pos).min(256 * 1024) as usize;
        let mut buf = vec![0u8; want];
        let n = f.read(&mut buf).await?;
        if n == 0 {
            return Err(std::io::Error::other("falta el archivo"));
        }
        buf.truncate(n);
        Ok(Some((Bytes::from(buf), (f, pos + n as u64, rx, true))))
    });
    let mut out = Response::builder()
        .status(if range.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
        .header(header::CONTENT_TYPE, audio_mime(&format!("x.{}", up.ext)))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, end - start + 1);
    if range.is_some() {
        out = out.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{total}"));
    }
    out.body(Body::from_stream(stream)).unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[derive(Deserialize)]
struct CoverQuery {
    s: Option<u32>,
}

async fn cover(State(web): State<Shared>, Path(key): Path<u64>, Query(q): Query<CoverQuery>) -> Response {
    if let Some(song) = library_file(&web, key) {
        return cover_of(&web, song, q.s).await;
    }
    let Some(path) = web.room.files.lock().unwrap().get(&key).cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let song = tokio::task::spawn_blocking(move || haze_core::library::read_file(&path)).await.ok().flatten();
    match song {
        Some(mut song) => {
            // Se guarda en el cache por clave, como las de la musica.
            song.file = key;
            cover_of(&web, std::sync::Arc::new(song), q.s).await
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct UploadQuery {
    size: u64,
    #[serde(default)]
    ext: String,
}

async fn upload(State(web): State<Shared>, Path(key): Path<u64>, Query(q): Query<UploadQuery>, body: Body) -> Response {
    if q.size == 0 || q.size > MAX_UPLOAD {
        return StatusCode::BAD_REQUEST.into_response();
    }
    // Solo lo que suena en la sala: no es un lugar para dejar archivos.
    let wanted = web.room.room.lock().unwrap().room.track.as_ref().is_some_and(|t: &Track| t.key == key);
    if !wanted {
        return StatusCode::CONFLICT.into_response();
    }
    let ext: String = q.ext.chars().filter(|c| c.is_ascii_alphanumeric()).take(5).collect::<String>().to_ascii_lowercase();
    let up = {
        let mut ups = web.room.uploads.lock().unwrap();
        if ups.contains_key(&key) || web.room.files.lock().unwrap().contains_key(&key) {
            return StatusCode::CONFLICT.into_response();
        }
        let up = std::sync::Arc::new(Upload {
            part: web.room.dir.join(format!("{key}.part")),
            ext: ext.clone(),
            size: q.size,
            written: watch::Sender::new(0),
        });
        ups.insert(key, up.clone());
        up
    };
    // Ya esta llegando: que no se lo pida a nadie mas.
    web.room.update(|inner| {
        if inner.room.track.as_ref().is_some_and(|t| t.key == key) {
            inner.room.upload = None;
        }
    });
    let res: Result<PathBuf, String> = async {
        let mut out = tokio::fs::File::create(&up.part).await.map_err(|e| e.to_string())?;
        let mut stream = body.into_data_stream();
        let mut n: u64 = 0;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| e.to_string())?;
            n += chunk.len() as u64;
            if n > q.size {
                return Err("mas grande de lo que dijo".into());
            }
            out.write_all(&chunk).await.map_err(|e| e.to_string())?;
            // Que lo lean los que esperan: el archivo ya tiene esos bytes.
            out.flush().await.map_err(|e| e.to_string())?;
            up.written.send_replace(n);
        }
        if n != q.size {
            return Err(format!("llegaron {n} de {} bytes", q.size));
        }
        drop(out);
        let dest = web.room.dir.join(if ext.is_empty() { key.to_string() } else { format!("{key}.{ext}") });
        tokio::fs::rename(&up.part, &dest).await.map_err(|e| e.to_string())?;
        Ok(dest)
    }
    .await;
    let status = match res {
        Ok(dest) => {
            web.room.files.lock().unwrap().insert(key, dest);
            info!("juntos: llego {key}");
            StatusCode::CREATED
        }
        Err(e) => {
            warn!("juntos: se corto la subida de {key}: {e}");
            up.written.send_replace(u64::MAX);
            let _ = tokio::fs::remove_file(&up.part).await;
            StatusCode::BAD_REQUEST
        }
    };
    web.room.uploads.lock().unwrap().remove(&key);
    status.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(key: u64) -> Track {
        Track { key, duration_ms: 200_000, ..Default::default() }
    }

    #[test]
    fn whoever_changes_the_song_first_wins_after_an_end() {
        let mut room = Room::default();
        assert!(act(&mut room, "a", Act::Track { track: track(1), position: 0.0, playing: true, base: None }, 0, |_| true));
        let v = room.version;
        // Los dos quieren el siguiente sobre la misma version: entra el primero.
        assert!(act(&mut room, "a", Act::Track { track: track(2), position: 0.0, playing: true, base: Some(v) }, 10, |_| true));
        assert!(!act(&mut room, "b", Act::Track { track: track(3), position: 0.0, playing: true, base: Some(v) }, 11, |_| true));
        assert_eq!(room.track.as_ref().map(|t| t.key), Some(2));
        // Elegido a mano, entra siempre.
        assert!(act(&mut room, "b", Act::Track { track: track(3), position: 0.0, playing: true, base: None }, 12, |_| true));
        assert_eq!(room.by, "b");
    }

    #[test]
    fn pause_keeps_the_position_and_play_goes_on_from_there() {
        let mut room = Room::default();
        act(&mut room, "a", Act::Track { track: track(1), position: 10.0, playing: true, base: None }, 1_000, |_| true);
        act(&mut room, "b", Act::Playing { playing: false }, 6_000, |_| true);
        assert_eq!((room.playing, room.position), (false, 15.0));
        act(&mut room, "a", Act::Playing { playing: true }, 60_000, |_| true);
        assert_eq!(room.position_at(61_000), 16.0);
        act(&mut room, "a", Act::Seek { position: 100.0 }, 62_000, |_| true);
        assert_eq!(room.position_at(62_500), 100.5);
    }

    #[test]
    fn a_file_the_server_lacks_is_asked_from_whoever_put_it() {
        let mut room = Room::default();
        act(&mut room, "a", Act::Track { track: track(1), position: 0.0, playing: true, base: None }, 0, |_| false);
        assert_eq!(room.upload.as_deref(), Some("a"));
        act(&mut room, "b", Act::Track { track: track(2), position: 0.0, playing: true, base: None }, 0, |_| true);
        assert_eq!(room.upload, None);
        // Los streams los abre cada uno.
        let yt = Track { url: "https://youtu.be/x".into(), ..Default::default() };
        act(&mut room, "a", Act::Track { track: yt, position: 0.0, playing: true, base: None }, 0, |_| false);
        assert_eq!(room.upload, None);
    }

    #[test]
    fn members_that_stop_asking_leave() {
        let mut inner = Inner::default();
        touch(&mut inner, "a", "Martin", 0);
        touch(&mut inner, "b", "", 10_000);
        prune(&mut inner, GONE_MS + 5_000);
        let names: Vec<_> = inner.room.members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Alguien"]);
    }
}
