//! Escuchar juntos: dos (o mas) Haze suenan lo mismo al mismo tiempo, cada uno con su
//! volumen. La sala vive en el server de casa (`apps/server`, puerto [`PORT`], aparte del
//! de sincronizar para poder darle acceso solo a esto a alguien de afuera por Tailscale).
//!
//! Nadie baja la musica del otro:
//!
//! - Un archivo que este aparato tiene (misma clave, ver [`crate::song::file_key`]) suena
//!   del disco.
//! - Si no, se escucha del server tal cual es el archivo (sin recodificar). Si el server
//!   tampoco lo tiene, el que lo puso lo sube como temporal (fuera de la musica del server)
//!   y los demas lo van escuchando mientras sube.
//! - YouTube lo abre cada uno directo.
//!
//! Cualquiera puede cambiar el tema, pausar o adelantar y les pasa a todos. "Siguiente"
//! sobre un tema que puso otro lo resuelve el que lo puso (con su cola); cuando un tema
//! termina, sigue la cola del que lo puso.
//!
//! La sala guarda que suena, si suena y en que segundo estaba a cierta hora del server.
//! Cada aparato pregunta seguido (el server contesta apenas cambia algo, o a los pocos
//! segundos) y corrige si se fue mas de [`TOLERANCE`] de donde deberia estar.

use serde::{Deserialize, Serialize};

use crate::song::{id_for, Song, SongKind};

/// Puerto de la sala.
pub const PORT: u16 = 7791;
/// Donde se busca la sala si no se puso otra: el server de casa por Tailscale (MagicDNS).
/// El nombre completo anda tambien desde otro tailnet (alguien con quien se compartio el
/// server); el corto, en los aparatos propios.
pub const DEFAULT_SERVER: &str = "mrtn-server.tailbce521.ts.net, mrtn-server";

/// Las direcciones donde buscar la sala: la de Ajustes si hay, si no las de sincronizar y
/// [`DEFAULT_SERVER`]. Se prueban todas a la vez (ver [`servers`]).
pub fn server_for(together: &str, sync: &str) -> String {
    if !together.trim().is_empty() {
        together.trim().to_string()
    } else if sync.trim().is_empty() {
        DEFAULT_SERVER.to_string()
    } else {
        format!("{}, {DEFAULT_SERVER}", sync.trim())
    }
}
/// Cuanto puede irse un aparato de la sala antes de que se lo corrija, en segundos.
pub const TOLERANCE: f64 = 0.3;
/// Cuanto espera el server un cambio antes de contestar igual, en ms.
pub const WAIT_MS: u64 = 4000;
/// Sin preguntar en este tiempo, un aparato sale de la sala, en ms.
pub const GONE_MS: i64 = 20_000;

/// Que suena en la sala.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Track {
    /// La clave del archivo; 0 si es un stream.
    pub key: u64,
    /// El link (YouTube) si es un stream.
    pub url: String,
    /// La extension del archivo ("mp3"), para subirlo y servirlo.
    pub ext: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub thumb: Option<String>,
}

impl Track {
    /// `None` si no se puede compartir (un archivo del que no se sabe la clave).
    pub fn of(song: &Song) -> Option<Track> {
        let stream = song.kind == SongKind::Stream;
        if !stream && song.file == 0 {
            return None;
        }
        let ext = if stream {
            String::new()
        } else {
            song.path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).filter(|e| e.len() <= 5).unwrap_or_default()
        };
        Some(Track {
            key: if stream { 0 } else { song.file_key() },
            url: if stream { song.path.clone() } else { String::new() },
            ext,
            title: song.title.clone(),
            artist: song.artist.clone(),
            album: song.album.clone(),
            duration_ms: song.duration_ms,
            thumb: song.thumb.clone(),
        })
    }

    /// Si `song` es este tema.
    pub fn is(&self, song: &Song) -> bool {
        if !self.url.is_empty() {
            song.path == self.url
        } else {
            self.key != 0 && song.file_key() == self.key
        }
    }

    pub fn duration(&self) -> f64 {
        self.duration_ms as f64 / 1000.0
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Member {
    pub id: String,
    pub name: String,
}

/// La sala, como la manda el server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Room {
    /// Sube con cualquier cambio (para esperar el proximo).
    pub seq: u64,
    /// Sube con cada cambio de lo que suena.
    pub version: u64,
    pub track: Option<Track>,
    pub playing: bool,
    /// Segundo del tema a la hora `at`.
    pub position: f64,
    /// Hora del server, en ms epoch.
    pub at: i64,
    /// Quien puso el tema.
    pub by: String,
    pub members: Vec<Member>,
    /// Pedidos de "siguiente" y "anterior" para el que puso el tema.
    pub next: u64,
    pub previous: u64,
    /// El server no tiene el archivo: tiene que subirlo este (el que lo puso).
    pub upload: Option<String>,
    /// Hora del server al contestar, en ms epoch.
    pub now: i64,
}

impl Room {
    /// En que segundo va a la hora `now` del server.
    pub fn position_at(&self, now: i64) -> f64 {
        if self.playing {
            self.position + (now - self.at) as f64 / 1000.0
        } else {
            self.position
        }
    }

    pub fn present(&self, member: &str) -> bool {
        self.members.iter().any(|m| m.id == member)
    }
}

/// Lo que se le pide a la sala.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Act {
    /// Poner un tema. Con `base`, solo si la sala sigue en esa version (al terminar un
    /// tema lo pueden querer cambiar dos a la vez: gana el primero).
    Track { track: Track, position: f64, playing: bool, base: Option<u64> },
    Playing { playing: bool },
    Seek { position: f64 },
    Next,
    Previous,
    Leave,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub member: String,
    pub name: String,
    pub act: Act,
}

/// Como va, para mostrar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Status {
    /// "off", "connecting" (buscando la sala), "on" o "away" (no se encontro).
    pub state: String,
    /// Los otros que estan en la sala.
    pub members: Vec<String>,
    /// Subiendo un tema para los demas.
    pub uploading: bool,
}

/// "100.64.0.7" → "http://100.64.0.7:7791". Varias separadas por comas, como en
/// [`crate::sync::servers`].
pub fn servers(server: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in server.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let s = s.trim().trim_end_matches('/');
        if s.is_empty() {
            continue;
        }
        let s = if s.contains("://") { s.to_string() } else { format!("http://{s}") };
        let host = s.split("://").nth(1).unwrap_or("");
        // El puerto de sincronizar (o ninguno) es el de la sala.
        let s = match host.rsplit_once(':') {
            Some((h, p)) if p == crate::sync::PORT.to_string() => {
                format!("{}://{h}:{PORT}", s.split("://").next().unwrap_or("http"))
            }
            Some(_) => s,
            None => format!("{s}:{PORT}"),
        };
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// La cancion que suena aca para un tema de la sala: el archivo de este aparato si lo
/// tiene (`local`), el link si es un stream, o si no el archivo desde el server.
pub fn song_for(track: &Track, local: Option<Song>, base: &str) -> Song {
    if !track.url.is_empty() {
        return Song {
            id: id_for(&track.url),
            path: track.url.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration_ms: track.duration_ms,
            mtime: 0,
            folder: String::new(),
            kind: SongKind::Stream,
            thumb: track.thumb.clone(),
            has_cover: track.thumb.is_some(),
            file: 0,
        };
    }
    if let Some(song) = local {
        return song;
    }
    let path = format!("{base}/together/audio/{}", track.key);
    Song {
        id: id_for(&path),
        // Es un archivo comun para el motor (no hay que pasarlo por yt-dlp).
        kind: SongKind::Local,
        title: track.title.clone(),
        artist: track.artist.clone(),
        album: track.album.clone(),
        duration_ms: track.duration_ms,
        mtime: 0,
        folder: String::new(),
        thumb: Some(format!("{base}/together/cover/{}", track.key)),
        has_cover: true,
        file: track.key,
        path,
    }
}

#[cfg(feature = "sync")]
pub use client::{start, Host, Session};

#[cfg(feature = "sync")]
mod client {
    use std::collections::HashSet;
    use std::io::Read;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::*;
    use crate::player::{Action, SharedPlayer};
    use crate::userdata::now_ms;

    /// Lo que pone cada app.
    pub trait Host: Send + Sync + 'static {
        /// El archivo de este aparato con esa clave, si lo tiene.
        fn local(&self, key: u64) -> Option<Song>;
        /// Abre el archivo de `song` para subirlo: lo que se lee y cuantos bytes son.
        fn open(&self, song: &Song) -> Option<(Box<dyn Read + Send>, u64)>;
        fn status(&self, status: &Status);
    }

    /// Escuchando juntos. Se sale con [`Session::stop`] (o al soltarla).
    pub struct Session {
        inner: Arc<Inner>,
    }

    struct Inner {
        member: String,
        name: String,
        bases: Vec<String>,
        player: SharedPlayer,
        host: Box<dyn Host>,
        agent: ureq::Agent,
        stop: AtomicBool,
        state: Mutex<State>,
        /// Ordenes de aca mandandose: mientras, lo que llega de la sala es viejo.
        sending: Arc<AtomicUsize>,
        uploading: Mutex<HashSet<u64>>,
    }

    #[derive(Default)]
    struct State {
        base: Option<String>,
        room: Room,
        /// Hora del server menos la de aca, en ms; y la vuelta mas corta con que se midio.
        offset: i64,
        best_rtt: Option<(i64, Instant)>,
        /// Los pedidos de siguiente/anterior que ya se atendieron.
        next: Option<u64>,
        previous: Option<u64>,
        last_fix: Option<Instant>,
        status: Status,
    }

    type Result<T> = std::result::Result<T, String>;

    /// Descuenta una orden al terminar de atenderla, salga como salga.
    struct Done<'a>(&'a AtomicUsize);

    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// Entra a la sala de `server` (vacio no anda). Lo que suena aca pasa a la sala si la
    /// sala no tenia nada; si tenia, aca suena lo de la sala.
    pub fn start(server: &str, name: &str, player: SharedPlayer, host: impl Host) -> Session {
        let member = format!("{:x}", id_for(&format!("{name}|{:?}|{}", Instant::now(), now_ms())));
        let (tx, rx) = mpsc::channel::<Action>();
        let inner = Arc::new(Inner {
            member,
            name: name.trim().to_string(),
            bases: servers(server),
            player,
            host: Box::new(host),
            agent: ureq::Agent::config_builder()
                .timeout_connect(Some(Duration::from_secs(3)))
                .timeout_global(Some(Duration::from_millis(WAIT_MS + 8000)))
                .http_status_as_error(false)
                .build()
                .into(),
            stop: AtomicBool::new(false),
            state: Mutex::new(State::default()),
            sending: Arc::new(AtomicUsize::new(0)),
            uploading: Mutex::new(HashSet::new()),
        });
        // Cuenta desde que la orden sale del reproductor hasta que la sala contesta.
        let sending = inner.sending.clone();
        let tx = Mutex::new(tx);
        inner.player.blocking_lock().set_together(Some(Box::new(move |action| {
            sending.fetch_add(1, Ordering::SeqCst);
            if tx.lock().unwrap().send(action).is_err() {
                sending.fetch_sub(1, Ordering::SeqCst);
            }
        })));
        inner.set_status("connecting", |_| {});
        let i = inner.clone();
        std::thread::spawn(move || i.poll_loop());
        let i = inner.clone();
        std::thread::spawn(move || i.action_loop(rx));
        Session { inner }
    }

    impl Session {
        pub fn status(&self) -> Status {
            self.inner.state.lock().unwrap().status.clone()
        }

        /// Sale de la sala. Lo que suena sigue hasta que termina y despues vuelve la cola
        /// de aca.
        pub fn stop(&self) {
            self.finish(false);
        }

        /// Como [`Session::stop`], pero suelta el reproductor antes de volver: para entrar
        /// enseguida a otra sala. No se puede llamar desde un hilo de async.
        pub fn stop_now(&self) {
            self.finish(true);
        }

        fn finish(&self, now: bool) {
            if self.inner.stop.swap(true, Ordering::SeqCst) {
                return;
            }
            if now {
                self.inner.player.blocking_lock().set_together(None);
            }
            // El resto en otro hilo: se puede parar desde donde no se puede esperar.
            let i = self.inner.clone();
            std::thread::spawn(move || {
                if !now {
                    i.player.blocking_lock().set_together(None);
                }
                let _ = i.send(Act::Leave);
            });
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            self.stop();
        }
    }

    impl Inner {
        fn set_status(&self, state: &str, f: impl FnOnce(&mut Status)) {
            if self.stop.load(Ordering::SeqCst) {
                return;
            }
            let status = {
                let mut s = self.state.lock().unwrap();
                let mut next = s.status.clone();
                next.state = state.into();
                f(&mut next);
                if next == s.status {
                    return;
                }
                s.status = next.clone();
                next
            };
            self.host.status(&status);
        }

        fn base(&self) -> Option<String> {
            self.state.lock().unwrap().base.clone()
        }

        /// La primera direccion que contesta como sala de Haze.
        fn find(&self) -> Option<String> {
            let (tx, rx) = mpsc::channel();
            for base in self.bases.clone() {
                let tx = tx.clone();
                let agent = self.agent.clone();
                std::thread::spawn(move || {
                    let ok = agent
                        .get(format!("{base}/together/health"))
                        .config()
                        .timeout_global(Some(crate::sync::PROBE))
                        .build()
                        .call()
                        .ok()
                        .filter(|r| r.status() == 200)
                        .and_then(|mut r| r.body_mut().read_json::<serde_json::Value>().ok())
                        .is_some_and(|v| v["app"] == "haze-together");
                    let _ = tx.send(ok.then_some(base));
                });
            }
            drop(tx);
            rx.iter().flatten().next()
        }

        /// Mide la diferencia de reloj con el server en un pedido que contesto enseguida.
        fn clock(&self, sent: i64, room: &Room) {
            let got = now_ms();
            let rtt = got - sent;
            let mut s = self.state.lock().unwrap();
            // Vale la medicion con la vuelta mas corta de los ultimos minutos.
            let better = match s.best_rtt {
                None => true,
                Some((best, when)) => rtt <= best || when.elapsed() > Duration::from_secs(120),
            };
            if better && room.now > 0 {
                s.offset = room.now - (sent + got) / 2;
                s.best_rtt = Some((rtt, Instant::now()));
            }
        }

        fn server_now(&self) -> i64 {
            now_ms() + self.state.lock().unwrap().offset
        }

        fn get(&self, since: Option<u64>) -> Result<Room> {
            let base = self.base().ok_or("sin sala")?;
            let mut url = format!(
                "{base}/together/state?member={}&name={}",
                crate::sync::encode(&self.member),
                crate::sync::encode(&self.name)
            );
            if let Some(since) = since {
                url.push_str(&format!("&since={since}"));
            }
            let sent = now_ms();
            let mut resp = self.agent.get(url).call().map_err(|e| e.to_string())?;
            if resp.status() != 200 {
                return Err(format!("la sala contesto {}", resp.status()));
            }
            let room: Room = resp.body_mut().read_json().map_err(|e| e.to_string())?;
            if since.is_none() {
                self.clock(sent, &room);
            }
            Ok(room)
        }

        fn send(&self, act: Act) -> Result<Room> {
            let base = self.base().ok_or("sin sala")?;
            let req = Request { member: self.member.clone(), name: self.name.clone(), act };
            let sent = now_ms();
            let mut resp = self
                .agent
                .post(format!("{base}/together/act"))
                .config()
                .timeout_global(Some(Duration::from_secs(8)))
                .build()
                .send_json(&req)
                .map_err(|e| e.to_string())?;
            // 409: alguien cambio el tema antes; igual llega la sala como quedo.
            if resp.status() != 200 && resp.status() != 409 {
                return Err(format!("la sala contesto {}", resp.status()));
            }
            let room: Room = resp.body_mut().read_json().map_err(|e| e.to_string())?;
            self.clock(sent, &room);
            Ok(room)
        }

        fn poll_loop(self: Arc<Self>) {
            let mut since: Option<u64> = None;
            let mut last_quick = Instant::now();
            while !self.stop.load(Ordering::SeqCst) {
                if self.base().is_none() {
                    match self.find() {
                        Some(base) => {
                            self.state.lock().unwrap().base = Some(base);
                            since = None;
                        }
                        None => {
                            self.set_status("away", |s| s.members.clear());
                            self.sleep(Duration::from_secs(10));
                            continue;
                        }
                    }
                }
                // Cada tanto un pedido que contesta enseguida, para medir el reloj.
                let quick = since.is_none() || last_quick.elapsed() > Duration::from_secs(30);
                if quick {
                    last_quick = Instant::now();
                }
                match self.get(if quick { None } else { since }) {
                    Ok(room) => {
                        let first = since.is_none();
                        since = Some(room.seq);
                        if first && room.track.is_none() {
                            self.seed();
                        }
                        self.on_room(room, false);
                    }
                    Err(_) => {
                        self.state.lock().unwrap().base = None;
                        self.set_status("connecting", |_| {});
                        self.sleep(Duration::from_secs(2));
                    }
                }
            }
        }

        fn sleep(&self, d: Duration) {
            let until = Instant::now() + d;
            while Instant::now() < until && !self.stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(200));
            }
        }

        /// La sala esta vacia: pasa a sonar lo que sonaba aca.
        fn seed(self: &Arc<Self>) {
            let (song, position, playing) = {
                let p = self.player.blocking_lock();
                let st = p.state();
                let Some(song) = st.song else { return };
                (song, p.live_position(), st.playing)
            };
            let Some(track) = Track::of(&song) else { return };
            if let Ok(room) = self.send(Act::Track { track, position, playing, base: None }) {
                self.on_room(room, true);
            }
        }

        /// Las ordenes de la persona, a la sala.
        fn action_loop(self: Arc<Self>, rx: mpsc::Receiver<Action>) {
            while let Ok(action) = rx.recv() {
                // Contado al salir del reproductor (ver `start`).
                let _done = Done(&self.sending);
                if self.stop.load(Ordering::SeqCst) {
                    break;
                }
                let room = self.state.lock().unwrap().room.clone();
                let act = match action {
                    Action::Track { song, position, playing, auto } => match Track::of(&song) {
                        Some(track) => Act::Track { track, position, playing, base: auto.then_some(room.version) },
                        None => continue,
                    },
                    Action::Playing(playing) => Act::Playing { playing },
                    Action::Seek(position) => Act::Seek { position },
                    // El que puso el tema esta: que lo resuelva el. Si no, la cola de aca.
                    Action::Next | Action::Previous if !(room.by != self.member && room.present(&room.by)) => {
                        let mut p = self.player.blocking_lock();
                        if action == Action::Next {
                            p.next_own();
                        } else {
                            p.previous_own();
                        }
                        continue;
                    }
                    Action::Next => Act::Next,
                    Action::Previous => Act::Previous,
                };
                if let Ok(room) = self.send(act) {
                    self.on_room(room, true);
                }
            }
        }

        fn on_room(self: &Arc<Self>, room: Room, mine: bool) {
            if self.stop.load(Ordering::SeqCst) {
                return;
            }
            // Mientras se manda una orden, lo que llega por la espera es de antes.
            if !mine && self.sending.load(Ordering::SeqCst) > 0 {
                return;
            }
            let (next, previous) = {
                let mut s = self.state.lock().unwrap();
                if room.version < s.room.version {
                    return;
                }
                let next = s.next.is_some_and(|n| room.next > n);
                let previous = s.previous.is_some_and(|n| room.previous > n);
                s.next = Some(room.next);
                s.previous = Some(room.previous);
                s.room = room.clone();
                (next, previous)
            };
            let others: Vec<String> =
                room.members.iter().filter(|m| m.id != self.member).map(|m| m.name.clone()).collect();
            self.set_status("on", |s| s.members = others);

            // Pidieron siguiente/anterior sobre un tema que puse yo.
            if room.by == self.member && (next || previous) {
                let mut p = self.player.blocking_lock();
                if next {
                    p.next_own();
                } else {
                    p.previous_own();
                }
                return;
            }
            if room.upload.as_deref() == Some(self.member.as_str()) {
                if let Some(track) = &room.track {
                    self.upload(track);
                }
            }
            self.apply(&room);
        }

        /// Pone aca lo que suena en la sala.
        fn apply(&self, room: &Room) {
            let Some(track) = &room.track else { return };
            let Some(base) = self.base() else { return };
            let now = self.server_now();
            let expected = room.position_at(now);
            let duration = track.duration();
            let mut p = self.player.blocking_lock();
            let st = p.state();
            let same = st.song.as_ref().is_some_and(|s| track.is(s));
            if !same {
                // Ya termino en la sala (y nadie eligio otro): no se arranca de nuevo.
                if duration > 0.0 && expected >= duration {
                    return;
                }
                let local = if track.key != 0 { self.host.local(track.key) } else { None };
                let song = Arc::new(song_for(track, local, &base));
                p.play_shared(song, expected, room.playing);
                self.state.lock().unwrap().last_fix = Some(Instant::now());
                return;
            }
            let ended = duration > 0.0 && expected >= duration - 0.5;
            if ended {
                // Lo puso otro y no eligio el siguiente: al rato sigue la cola de aca.
                if room.playing && room.by != self.member && expected > duration + 3.0 && p.is_shared() {
                    p.end_own();
                }
                return;
            }
            if st.playing != room.playing {
                p.apply_playing(room.playing);
            }
            if st.buffering {
                return;
            }
            let off = (p.live_position() - expected).abs();
            let mut s = self.state.lock().unwrap();
            let recent = s.last_fix.is_some_and(|t| t.elapsed() < Duration::from_secs(4));
            if off > TOLERANCE && (!recent || !room.playing) {
                s.last_fix = Some(Instant::now());
                drop(s);
                p.apply_seek(expected);
            }
        }

        /// Sube el archivo de lo que suena aca para los demas, una vez.
        fn upload(self: &Arc<Self>, track: &Track) {
            if !self.uploading.lock().unwrap().insert(track.key) {
                return;
            }
            let opened = (|| {
                let song = self.player.blocking_lock().state().song.filter(|s| track.is(s) && !s.path.starts_with("http"))?;
                let base = self.base()?;
                let (reader, size) = self.host.open(&song)?;
                Some((base, reader, size))
            })();
            let Some((base, reader, size)) = opened else {
                self.uploading.lock().unwrap().remove(&track.key);
                return;
            };
            self.set_status("on", |s| s.uploading = true);
            let me = self.clone();
            let key = track.key;
            let url = format!("{base}/together/upload/{key}?size={size}&ext={}", crate::sync::encode(&track.ext));
            std::thread::spawn(move || {
                let res = me
                    .agent
                    .put(url)
                    .header("Content-Length", size.to_string())
                    .config()
                    // Tope generoso (32 KB/s): si se corta la red no queda colgado.
                    .timeout_global(Some(Duration::from_secs(60 + size / (32 * 1024))))
                    .build()
                    .send(ureq::SendBody::from_owned_reader(reader));
                let ok = matches!(&res, Ok(r) if r.status().is_success());
                let mut up = me.uploading.lock().unwrap();
                if !ok {
                    // Que se pueda probar de nuevo si la sala lo sigue pidiendo.
                    up.remove(&key);
                }
                drop(up);
                me.set_status("on", |s| s.uploading = false);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(path: &str, kind: SongKind, file: u64) -> Song {
        Song {
            id: id_for(path),
            path: path.into(),
            title: "t".into(),
            artist: "a".into(),
            album: String::new(),
            duration_ms: 180_000,
            mtime: 0,
            folder: String::new(),
            kind,
            thumb: None,
            has_cover: false,
            file,
        }
    }

    #[test]
    fn addresses_use_the_room_port() {
        assert_eq!(servers("100.100.167.102"), ["http://100.100.167.102:7791"]);
        assert_eq!(
            servers("192.168.0.100:7790, http://srv:9000/"),
            ["http://192.168.0.100:7791", "http://srv:9000"]
        );
        assert!(servers(" ").is_empty());
        assert_eq!(
            servers(&server_for("", "")),
            ["http://mrtn-server.tailbce521.ts.net:7791", "http://mrtn-server:7791"]
        );
        assert_eq!(servers(&server_for("", "192.168.0.100")).len(), 3);
        assert_eq!(servers(&server_for("10.0.0.1", "192.168.0.100")), ["http://10.0.0.1:7791"]);
    }

    #[test]
    fn tracks_match_by_file_or_link() {
        let a = song("C:/m/All/a.mp3", SongKind::Local, 42);
        let t = Track::of(&a).unwrap();
        assert_eq!((t.key, t.ext.as_str()), (42, "mp3"));
        // El mismo archivo en otra carpeta, o el que viene del server, es el mismo tema.
        assert!(t.is(&song("C:/m/Rock/a.mp3", SongKind::Local, 42)));
        assert!(t.is(&song_for(&t, None, "http://srv:7791")));
        assert!(!t.is(&song("C:/m/All/b.mp3", SongKind::Local, 43)));

        let yt = song("https://www.youtube.com/watch?v=x", SongKind::Stream, 0);
        let t = Track::of(&yt).unwrap();
        assert_eq!(t.key, 0);
        assert!(t.is(&song_for(&t, None, "http://srv:7791")));
        // Sin clave de archivo no se puede compartir.
        assert!(Track::of(&song("C:/m/x.mp3", SongKind::Local, 0)).is_none());
    }

    #[test]
    fn a_missing_file_streams_from_the_room_and_a_local_one_from_disk() {
        let t = Track { key: 7, ext: "flac".into(), title: "t".into(), duration_ms: 1000, ..Default::default() };
        let remote = song_for(&t, None, "http://srv:7791");
        assert_eq!(remote.path, "http://srv:7791/together/audio/7");
        assert_eq!(remote.kind, SongKind::Local);
        assert_eq!(remote.file_key(), 7);
        let mine = song("D:/m/t.flac", SongKind::Local, 7);
        assert_eq!(song_for(&t, Some(mine.clone()), "http://srv:7791"), mine);
    }

    #[test]
    fn position_runs_only_while_playing() {
        let room = Room { playing: true, position: 10.0, at: 1_000, ..Default::default() };
        assert_eq!(room.position_at(3_500), 12.5);
        let paused = Room { playing: false, ..room };
        assert_eq!(paused.position_at(3_500), 10.0);
    }
}
