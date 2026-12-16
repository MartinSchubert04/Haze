//! Escuchar juntos: dos (o mas) Haze suenan lo mismo al mismo tiempo, cada uno con su
//! volumen. La sala vive en el server de casa (`apps/server`, puerto [`PORT`], aparte del
//! de sincronizar para poder darle acceso solo a esto a alguien de afuera por Tailscale).
//!
//! Nadie baja la musica del otro:
//!
//! - Un archivo que este aparato tiene (misma clave, ver [`crate::song::file_key`]) suena
//!   del disco.
//! - Si no, se escucha del server tal cual es el archivo (sin recodificar). Si el server
//!   tampoco lo tiene, el que lo agrego lo sube como temporal (fuera de la musica del
//!   server, apenas lo agrega) y los demas lo van escuchando mientras sube.
//! - YouTube lo abre cada uno directo.
//!
//! La sala tiene su propia cola. Mientras esta vacia cada uno escucha lo suyo, sin nada
//! en comun. Lo que alguien agrega a esa cola suena para todos (enseguida si no sonaba
//! nada juntos, si no despues de lo que suena); cuando se termina la cola, cada uno vuelve
//! a lo suyo donde lo dejo. Sobre lo que suena juntos cualquiera pausa, adelanta o pasa al
//! siguiente y les pasa a todos; elegir otro tema de la musica propia sale de ese tema
//! (los demas siguen) y se vuelve a entrar con el proximo de la cola.
//!
//! La sala guarda que suena, si suena y en que segundo estaba a cierta hora del server.
//! Cada aparato espera los cambios (el server contesta apenas cambia algo), mide el reloj
//! del server como NTP (`/together/clock`, quedandose con la vuelta mas corta) y se
//! mantiene a tiempo solo: las diferencias chicas apurando o frenando apenas (ver
//! [`speed_for`]), sin saltar, que en Android se escucha como un corte.

use serde::{Deserialize, Serialize};

use crate::song::{id_for, Song, SongKind};

/// Puerto de la sala.
pub const PORT: u16 = 7791;
/// Donde se busca la sala si no se puso otra: el server de casa por Tailscale (MagicDNS).
/// El nombre completo anda tambien desde otro tailnet (alguien con quien se compartio el
/// server); el corto, en los aparatos propios.
/// La IP de Tailscale va tambien por si el DNS de Tailscale no anda en ese aparato.
pub const DEFAULT_SERVER: &str = "mrtn-server.tailbce521.ts.net, mrtn-server, 100.100.167.102";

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

// Como se mantiene a tiempo cada aparato, como los sistemas de audio sincronizado
// (Snapcast y parecidos): saltar se escucha como un corte (Android rearma el buffer), asi
// que las diferencias chicas se corrigen tocando apenas la velocidad, sin cambiar el tono,
// hasta alcanzar a la sala. Solo una diferencia grande se salta, y aprendiendo cuanto
// tarda este aparato en volver a sonar, para caer justo.

/// Hasta cuanto se corrige con la velocidad; mas que esto se salta. En segundos.
pub const HARD: f64 = 1.5;
/// Desde cuanta diferencia (s) se empieza a corregir, y hasta cuanto se sigue una vez
/// empezado: asi la velocidad cambia dos veces por correccion y no a cada medicion (que
/// en Android tiene unos ms de ruido).
pub const START: f64 = 0.08;
pub const DEADBAND: f64 = 0.02;
/// Cada cuanto se mira la diferencia.
pub const TUNE_EVERY: std::time::Duration = std::time::Duration::from_millis(400);
/// Despues de cargar o saltar, cuanto se espera a que suene parejo antes de medir.
pub const SETTLE: std::time::Duration = std::time::Duration::from_millis(1500);
/// Saltar mientras suena, como mucho una vez cada tanto.
pub const FIX_EVERY: std::time::Duration = std::time::Duration::from_secs(10);
/// La velocidad para alcanzar a la sala estando `off` segundos adelante (negativo: atras),
/// sonando a `speed`: 2% (3% si falta mucho) mas lento o mas rapido hasta llegar.
pub fn speed_for(off: f64, speed: f64) -> f64 {
    let fixing = speed != 1.0 && (speed < 1.0) == (off > 0.0);
    if off.abs() > START || (fixing && off.abs() > DEADBAND) {
        let step = if off.abs() > 0.5 { 0.03 } else { 0.02 };
        1.0 - step * off.signum()
    } else {
        1.0
    }
}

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

/// Un tema de la cola de la sala.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Entry {
    /// Unico en la sala.
    pub id: u64,
    pub track: Track,
    /// Quien lo agrego (id de miembro) y como se llama.
    pub by: String,
    pub name: String,
    /// El server no tiene el archivo: lo tiene que subir `by`.
    pub missing: bool,
}

/// La sala, como la manda el server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Room {
    /// Sube con cualquier cambio (para esperar el proximo).
    pub seq: u64,
    /// Sube con cada cambio de lo que suena o de la cola.
    pub version: u64,
    /// Lo que suena para todos; `None`: cada uno escucha lo suyo.
    pub current: Option<Entry>,
    /// Lo que sigue despues de `current`.
    pub queue: Vec<Entry>,
    pub playing: bool,
    /// Segundo de `current` a la hora `at`.
    pub position: f64,
    /// Hora del server, en ms epoch.
    pub at: i64,
    pub members: Vec<Member>,
    /// El ultimo id de [`Entry`] que se dio.
    pub last_id: u64,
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

    fn current_is(&self, id: u64) -> bool {
        self.current.as_ref().is_some_and(|e| e.id == id)
    }

    /// Pasa al siguiente de la cola, o a nada.
    fn advance(&mut self, now: i64) {
        self.current = if self.queue.is_empty() { None } else { Some(self.queue.remove(0)) };
        self.position = 0.0;
        self.at = now;
        self.playing = self.current.is_some();
        self.version += 1;
    }

    /// Aplica una orden de `member`. `has_audio`: si el server tiene ese archivo.
    pub fn apply(&mut self, member: &str, act: Act, now: i64, has_audio: impl Fn(u64) -> bool) {
        match act {
            Act::Add { track } => {
                self.last_id += 1;
                let name = self.members.iter().find(|m| m.id == member).map(|m| m.name.clone()).unwrap_or_default();
                let entry = Entry {
                    id: self.last_id,
                    missing: track.key != 0 && !has_audio(track.key),
                    track,
                    by: member.to_string(),
                    name,
                };
                if self.current.is_none() {
                    // No sonaba nada juntos: empieza ya para todos.
                    self.current = Some(entry);
                    self.position = 0.0;
                    self.at = now;
                    self.playing = true;
                } else {
                    self.queue.push(entry);
                }
                self.version += 1;
            }
            Act::Remove { id } => {
                if self.current_is(id) {
                    self.advance(now);
                } else if self.queue.iter().any(|e| e.id == id) {
                    self.queue.retain(|e| e.id != id);
                    self.version += 1;
                }
            }
            // Termino (o "siguiente"): lo manda cada uno, vale el primero.
            Act::Skip { id } => {
                if self.current_is(id) {
                    self.advance(now);
                }
            }
            Act::Playing { id, playing, position } => {
                if self.current_is(id) && self.playing != playing {
                    self.position = match position {
                        Some(p) if !playing => p.max(0.0),
                        _ => self.position_at(now),
                    };
                    let duration = self.current.as_ref().map(|e| e.track.duration()).unwrap_or(0.0);
                    // Terminado: "play" vuelve a empezar.
                    if playing && duration > 0.0 && self.position >= duration {
                        self.position = 0.0;
                    }
                    self.at = now;
                    self.playing = playing;
                    self.version += 1;
                }
            }
            Act::Seek { id, position } => {
                if self.current_is(id) {
                    self.position = position.max(0.0);
                    self.at = now;
                    self.version += 1;
                }
            }
            Act::Leave => {}
        }
    }

    /// Saca lo que falta subir y el que lo tenia ya no esta: nadie lo podria escuchar.
    pub fn drop_orphans(&mut self, now: i64) {
        let gone = |e: &Entry, members: &[Member]| e.missing && !members.iter().any(|m| m.id == e.by);
        let before = self.queue.len();
        let members = self.members.clone();
        self.queue.retain(|e| !gone(e, &members));
        if self.queue.len() != before {
            self.version += 1;
        }
        if self.current.as_ref().is_some_and(|e| gone(e, &members)) {
            self.advance(now);
        }
    }
}

/// Lo que se le pide a la sala.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Act {
    /// Agregar a la cola de la sala (si no suena nada juntos, empieza ya).
    Add { track: Track },
    /// Sacar de la cola (o cortar lo que suena).
    Remove { id: u64 },
    /// `id` termino o alguien paso al siguiente.
    Skip { id: u64 },
    /// `position`: al pausar, donde quedo el que pauso (la sala pausa ahi).
    Playing {
        id: u64,
        playing: bool,
        #[serde(default)]
        position: Option<f64>,
    },
    Seek { id: u64, position: f64 },
    Leave,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    pub member: String,
    pub name: String,
    pub act: Act,
}

/// Un tema de la cola, para mostrar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Item {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub thumb: Option<String>,
    pub duration_ms: u64,
    /// Quien lo agrego.
    pub by: String,
    pub mine: bool,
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
    /// Lo que suena juntos y lo que sigue.
    pub current: Option<Item>,
    pub queue: Vec<Item>,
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
    use std::collections::{HashSet, VecDeque};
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
        /// Abre el archivo de `song` para subirlo: lo que se lee, cuantos bytes son y la
        /// extension ("mp3"; en Android `song.path` es un `content://` sin extension).
        fn open(&self, song: &Song) -> Option<(Box<dyn Read + Send>, u64, String)>;
        fn status(&self, status: &Status);
        /// La version de la app, para ver en `/together/debug`.
        fn version(&self) -> String {
            String::new()
        }
    }

    /// Escuchando juntos. Se sale con [`Session::stop`] (o al soltarla).
    pub struct Session {
        inner: Arc<Inner>,
    }

    struct Inner {
        member: String,
        name: String,
        version: String,
        bases: Vec<String>,
        player: SharedPlayer,
        host: Box<dyn Host>,
        agent: ureq::Agent,
        stop: AtomicBool,
        state: Mutex<State>,
        /// Ordenes de aca mandandose: mientras, lo que llega de la sala es viejo.
        sending: Arc<AtomicUsize>,
        /// Lo que ya se subio o se esta subiendo, y cuantos se estan subiendo.
        uploading: Mutex<HashSet<u64>>,
        active: AtomicUsize,
    }

    #[derive(Default)]
    struct State {
        base: Option<String>,
        room: Room,
        /// Mediciones del reloj del server: (vuelta, diferencia), en ms. Vale la de la vuelta
        /// mas corta (la que menos pudo demorarse de un lado).
        clock: VecDeque<(i64, i64)>,
        /// Ultima carga o salto: hasta [`SETTLE`] despues no se mide.
        last_fix: Option<Instant>,
        /// Despues de una carga o un salto, la primera medicion dice cuanto tardo en volver
        /// a sonar; el numero es cuantos saltos van desde la carga.
        learn: Option<u8>,
        /// Solo en la sala, la ultima vez que la sala se puso donde suena aca.
        anchored: Option<Instant>,
        /// Cuanto tarda este aparato en volver a sonar despues de cargar o saltar, en
        /// segundos: se carga o salta eso mas adelante para caer justo.
        lead: f64,
        /// El tema de la sala que suena aca.
        joined: Option<u64>,
        /// El tema de la sala del que se salio esta persona (eligio algo suyo).
        left: Option<u64>,
        /// Ya se aviso que termino.
        ended: Option<u64>,
        /// Para `/together/debug`: la ultima diferencia (s), saltos y cargas.
        off: f64,
        fixes: u32,
        loads: u32,
        status: Status,
    }

    impl State {
        /// Hora del server menos la de aca, en ms.
        fn offset(&self) -> i64 {
            self.clock.iter().min_by_key(|(rtt, _)| *rtt).map_or(0, |(_, off)| *off)
        }

        fn rtt(&self) -> i64 {
            self.clock.iter().map(|(rtt, _)| *rtt).min().unwrap_or(-1)
        }
    }

    type Result<T> = std::result::Result<T, String>;

    /// Descuenta una orden al terminar de atenderla, salga como salga.
    struct Done<'a>(&'a AtomicUsize);

    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    /// Entra a la sala de `server` (las direcciones de [`servers`]). Hasta que alguien
    /// agregue algo a la cola de la sala, aca sigue sonando lo de aca.
    pub fn start(server: &str, name: &str, player: SharedPlayer, host: impl Host) -> Session {
        let member = format!("{:x}", id_for(&format!("{name}|{:?}|{}", Instant::now(), now_ms())));
        let (tx, rx) = mpsc::channel::<Action>();
        let inner = Arc::new(Inner {
            member,
            name: name.trim().to_string(),
            version: host.version(),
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
            active: AtomicUsize::new(0),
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
        let i = inner.clone();
        std::thread::spawn(move || i.clock_loop());
        let i = inner.clone();
        std::thread::spawn(move || i.tune_loop());
        Session { inner }
    }

    impl Session {
        pub fn status(&self) -> Status {
            self.inner.state.lock().unwrap().status.clone()
        }

        /// Agrega `song` a la cola de la sala. Espera la respuesta: no llamar desde un
        /// hilo de async.
        pub fn add(&self, song: &Song) -> Result<()> {
            let track = Track::of(song).ok_or("Ese tema no se puede compartir")?;
            let room = self.inner.send(Act::Add { track })?;
            self.inner.on_room(room, true);
            Ok(())
        }

        /// Saca un tema de la cola de la sala (o corta el que suena, para todos).
        pub fn remove(&self, id: u64) -> Result<()> {
            let room = self.inner.send(Act::Remove { id })?;
            self.inner.on_room(room, true);
            Ok(())
        }

        /// Sale de la sala. Lo que suena juntos sigue hasta que termina y despues vuelve
        /// lo de aca.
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

        /// Una medicion del reloj del server, como NTP: un pedido chiquito que contesta
        /// enseguida, y se toma que el server la leyo a mitad de camino.
        fn measure_clock(&self) -> bool {
            let Some(base) = self.base() else { return false };
            let sent = now_ms();
            let resp = self
                .agent
                .get(format!("{base}/together/clock"))
                .config()
                .timeout_global(Some(Duration::from_secs(2)))
                .build()
                .call();
            let got = now_ms();
            let Some(server) = resp.ok().filter(|r| r.status() == 200).and_then(|mut r| r.body_mut().read_json::<serde_json::Value>().ok()).and_then(|v| v["now"].as_i64()) else {
                return false;
            };
            let mut s = self.state.lock().unwrap();
            s.clock.push_back((got - sent, server - (sent + got) / 2));
            // Las ultimas: si cambia la red, en un rato vale lo nuevo.
            while s.clock.len() > 16 {
                s.clock.pop_front();
            }
            true
        }

        fn clock_loop(self: Arc<Self>) {
            let mut base = None;
            while !self.stop.load(Ordering::SeqCst) {
                let now = self.base();
                if now.is_some() && now != base {
                    // Sala nueva: varias seguidas para arrancar bien.
                    self.state.lock().unwrap().clock.clear();
                    for _ in 0..6 {
                        self.measure_clock();
                        std::thread::sleep(Duration::from_millis(60));
                    }
                    base = now;
                } else if now.is_some() {
                    self.measure_clock();
                }
                self.sleep(Duration::from_secs(5));
            }
        }

        fn server_now(&self) -> i64 {
            now_ms() + self.state.lock().unwrap().offset()
        }

        fn get(&self, since: Option<u64>) -> Result<Room> {
            let base = self.base().ok_or("sin sala")?;
            let diag = {
                let s = self.state.lock().unwrap();
                format!(
                    "&app={}&off={}&speed={:.4}&lead={}&rtt={}&fixes={}&loads={}",
                    crate::sync::encode(&self.version),
                    (s.off * 1000.0).round() as i64,
                    self.player.try_lock().map(|p| p.speed()).unwrap_or(1.0),
                    (s.lead * 1000.0).round() as i64,
                    s.rtt(),
                    s.fixes,
                    s.loads,
                )
            };
            let mut url = format!(
                "{base}/together/state?member={}&name={}{diag}",
                crate::sync::encode(&self.member),
                crate::sync::encode(&self.name)
            );
            if let Some(since) = since {
                url.push_str(&format!("&since={since}"));
            }
            let mut resp = self.agent.get(url).call().map_err(|e| e.to_string())?;
            if resp.status() != 200 {
                return Err(format!("la sala contesto {}", resp.status()));
            }
            resp.body_mut().read_json().map_err(|e| e.to_string())
        }

        fn send(&self, act: Act) -> Result<Room> {
            let base = self.base().ok_or("Todavía no se encontró la sala")?;
            let req = Request { member: self.member.clone(), name: self.name.clone(), act };
            let mut resp = self
                .agent
                .post(format!("{base}/together/act"))
                .config()
                .timeout_global(Some(Duration::from_secs(8)))
                .build()
                .send_json(&req)
                .map_err(|e| e.to_string())?;
            if resp.status() != 200 {
                return Err(format!("la sala contesto {}", resp.status()));
            }
            resp.body_mut().read_json().map_err(|e| e.to_string())
        }

        fn poll_loop(self: Arc<Self>) {
            let mut since: Option<u64> = None;
            while !self.stop.load(Ordering::SeqCst) {
                if self.base().is_none() {
                    match self.find() {
                        Some(base) => {
                            self.state.lock().unwrap().base = Some(base);
                            since = None;
                        }
                        None => {
                            self.set_status("away", |s| s.members.clear());
                            self.lost();
                            self.sleep(Duration::from_secs(10));
                            continue;
                        }
                    }
                }
                match self.get(since) {
                    Ok(room) => {
                        since = Some(room.seq);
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

        /// Sin sala: si lo de la sala ya no suena, vuelve lo de aca (no queda mudo).
        fn lost(&self) {
            let mut p = self.player.blocking_lock();
            if p.is_shared() && !p.state().playing {
                p.leave_shared();
                self.state.lock().unwrap().joined = None;
            }
        }

        fn sleep(&self, d: Duration) {
            let until = Instant::now() + d;
            while Instant::now() < until && !self.stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(100));
            }
        }

        /// Las ordenes de la persona sobre lo que suena juntos, a la sala.
        fn action_loop(self: Arc<Self>, rx: mpsc::Receiver<Action>) {
            while let Ok(action) = rx.recv() {
                // Contado al salir del reproductor (ver `start`).
                let _done = Done(&self.sending);
                if self.stop.load(Ordering::SeqCst) {
                    break;
                }
                let joined = {
                    let mut s = self.state.lock().unwrap();
                    let joined = s.joined;
                    if action == Action::Left {
                        s.left = joined;
                        s.joined = None;
                    }
                    joined
                };
                let Some(id) = joined else { continue };
                let act = match action {
                    Action::Playing(playing) => {
                        let position = (!playing).then(|| self.player.blocking_lock().live_position());
                        Act::Playing { id, playing, position }
                    }
                    Action::Seek(position) => Act::Seek { id, position },
                    Action::Next | Action::Ended => {
                        self.state.lock().unwrap().ended = Some(id);
                        Act::Skip { id }
                    }
                    Action::Left => continue,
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
            {
                let mut s = self.state.lock().unwrap();
                if room.version < s.room.version {
                    return;
                }
                s.room = room.clone();
            }
            let item = |e: &Entry| Item {
                id: e.id,
                title: e.track.title.clone(),
                artist: e.track.artist.clone(),
                thumb: e.track.thumb.clone(),
                duration_ms: e.track.duration_ms,
                by: e.name.clone(),
                mine: e.by == self.member,
            };
            let others: Vec<String> =
                room.members.iter().filter(|m| m.id != self.member).map(|m| m.name.clone()).collect();
            let current = room.current.as_ref().map(item);
            let queue: Vec<Item> = room.queue.iter().map(item).collect();
            self.set_status("on", |s| {
                s.members = others;
                s.current = current;
                s.queue = queue;
            });

            // Lo que agrego esta persona y el server no tiene: se sube apenas se agrega.
            for e in room.current.iter().chain(&room.queue) {
                if e.missing && e.by == self.member {
                    self.upload(&e.track);
                }
            }
            if let Some(id) = self.apply(&room) {
                // Ya termino y nadie lo aviso (la duracion no era exacta, o el motor no dijo
                // nada): pasa al siguiente.
                if let Ok(room) = self.send(Act::Skip { id }) {
                    self.on_room(room, true);
                }
            }
        }

        /// Pone aca lo que suena en la sala: el tema y si suena. La diferencia de tiempo
        /// la corrige [`Inner::tune`]. Devuelve el tema si hay que avisar que termino.
        fn apply(&self, room: &Room) -> Option<u64> {
            let base = self.base()?;
            let now = self.server_now();
            let mut p = self.player.blocking_lock();
            let mut s = self.state.lock().unwrap();
            let Some(entry) = &room.current else {
                // Se termino la cola: cada uno vuelve a lo suyo.
                s.joined = None;
                s.left = None;
                drop(s);
                p.leave_shared();
                return None;
            };
            if s.left == Some(entry.id) {
                return None;
            }
            let track = &entry.track;
            let expected = room.position_at(now);
            let duration = track.duration();
            let over = duration > 0.0 && expected >= duration - 0.5;
            let late = room.playing && duration > 0.0 && expected > duration + 3.0 && s.ended != Some(entry.id);
            if s.joined != Some(entry.id) || !p.is_shared() {
                // Ya termino en la sala: se espera el proximo.
                if over {
                    return late.then(|| {
                        s.ended = Some(entry.id);
                        entry.id
                    });
                }
                let local = if track.key != 0 { self.host.local(track.key) } else { None };
                let song = Arc::new(song_for(track, local, &base));
                s.joined = Some(entry.id);
                s.last_fix = Some(Instant::now());
                s.learn = room.playing.then_some(0);
                s.loads += 1;
                // Mas adelante lo que tarda en arrancar.
                let start = if room.playing && expected > 0.0 { expected + s.lead } else { expected };
                drop(s);
                p.play_shared(song, start, room.playing);
                return None;
            }
            if over {
                return late.then(|| {
                    s.ended = Some(entry.id);
                    entry.id
                });
            }
            let st = p.state();
            if st.playing != room.playing {
                p.apply_playing(room.playing);
                if room.playing {
                    s.last_fix = Some(Instant::now());
                }
            }
            // En pausa saltar no se escucha: se deja justo.
            if !room.playing && !st.buffering && (p.live_position() - expected).abs() > 0.05 {
                drop(s);
                p.apply_seek(expected);
            }
            None
        }

        fn tune_loop(self: Arc<Self>) {
            while !self.stop.load(Ordering::SeqCst) {
                std::thread::sleep(TUNE_EVERY);
                if let Some(act) = self.tune() {
                    if let Ok(room) = self.send(act) {
                        self.on_room(room, true);
                    }
                }
            }
        }

        /// Mantiene a tiempo lo que suena: la diferencia chica con la velocidad, la grande
        /// saltando (ver [`HARD`]). Solo en la sala, en cambio, la sala se pone donde suena
        /// aca (lo que devuelve, para mandar): asi el que entre cae justo y nadie salta.
        fn tune(&self) -> Option<Act> {
            let room = self.state.lock().unwrap().room.clone();
            let mut p = self.player.blocking_lock();
            let mut s = self.state.lock().unwrap();
            let entry = room.current.as_ref().filter(|e| s.joined == Some(e.id) && p.is_shared())?;
            let st = p.state();
            let duration = entry.track.duration();
            let expected = room.position_at(now_ms() + s.offset());
            let alone = room.members.iter().all(|m| m.id == self.member);
            let settling = s.last_fix.is_some_and(|t| t.elapsed() < SETTLE);
            if !room.playing || !st.playing || st.buffering || settling || (duration > 0.0 && expected >= duration - 1.0) {
                return None;
            }
            let live = p.live_position();
            let off = live - expected;
            s.off = off;
            let jumps = s.learn.take();
            if jumps.is_some() {
                // Recien cargado o saltado: lo que falto es lo que tarda en volver a sonar.
                s.lead = (s.lead - off).clamp(0.0, 2.0);
            }
            if alone {
                p.set_speed(1.0);
                let anchored = s.anchored.is_some_and(|t| t.elapsed() < FIX_EVERY);
                if off.abs() > 0.25 && !anchored {
                    s.anchored = Some(Instant::now());
                    return Some(Act::Seek { id: entry.id, position: live });
                }
                return None;
            }
            // Recien empezado aca (cargo tarde): un salto ahora no se nota, con lo aprendido.
            let fresh = jumps.is_some_and(|n| n < 2) && off.abs() > 0.25;
            let recent = s.last_fix.is_some_and(|t| t.elapsed() < FIX_EVERY);
            if fresh || (off.abs() > HARD && !recent) {
                s.last_fix = Some(Instant::now());
                s.learn = Some(jumps.map_or(1, |n| n + 1));
                s.fixes += 1;
                let target = expected + s.lead;
                drop(s);
                p.set_speed(1.0);
                p.apply_seek(target);
                return None;
            }
            let speed = speed_for(off, p.speed());
            p.set_speed(speed);
            None
        }

        /// Sube un archivo de aca que agrego esta persona, una vez.
        fn upload(self: &Arc<Self>, track: &Track) {
            if !self.uploading.lock().unwrap().insert(track.key) {
                return;
            }
            let opened = (|| {
                let song = self.host.local(track.key)?;
                let base = self.base()?;
                let (reader, size, ext) = self.host.open(&song)?;
                Some((base, reader, size, ext))
            })();
            let Some((base, reader, size, ext)) = opened else {
                self.uploading.lock().unwrap().remove(&track.key);
                return;
            };
            let ext = if ext.is_empty() { track.ext.clone() } else { ext.to_ascii_lowercase() };
            self.active.fetch_add(1, Ordering::SeqCst);
            self.set_status("on", |s| s.uploading = true);
            let me = self.clone();
            let key = track.key;
            let url = format!("{base}/together/upload/{key}?size={size}&ext={}", crate::sync::encode(&ext));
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
                let busy = me.active.fetch_sub(1, Ordering::SeqCst) > 1;
                me.set_status("on", |s| s.uploading = busy);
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
            ["http://mrtn-server.tailbce521.ts.net:7791", "http://mrtn-server:7791", "http://100.100.167.102:7791"]
        );
        assert_eq!(servers(&server_for("", "192.168.0.100")).len(), 4);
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

    fn track(key: u64) -> Track {
        Track { key, duration_ms: 200_000, ..Default::default() }
    }

    fn keys(room: &Room) -> (Option<u64>, Vec<u64>) {
        (room.current.as_ref().map(|e| e.track.key), room.queue.iter().map(|e| e.track.key).collect())
    }

    #[test]
    fn the_room_queue_starts_right_away_then_waits_its_turn_and_empties() {
        let mut room = Room::default();
        room.apply("a", Act::Add { track: track(1) }, 1_000, |_| true);
        assert_eq!(keys(&room), (Some(1), vec![]));
        assert!(room.playing);
        room.apply("b", Act::Add { track: track(2) }, 2_000, |_| true);
        room.apply("a", Act::Add { track: track(3) }, 3_000, |_| true);
        assert_eq!(keys(&room), (Some(1), vec![2, 3]));

        // Los dos avisan que termino: pasa una sola vez.
        let id = room.current.as_ref().unwrap().id;
        room.apply("a", Act::Skip { id }, 200_000, |_| true);
        room.apply("b", Act::Skip { id }, 200_100, |_| true);
        assert_eq!(keys(&room), (Some(2), vec![3]));
        assert_eq!(room.position_at(201_000), 1.0);

        // Sacar el que sigue; despues se termina la cola y cada uno vuelve a lo suyo.
        let three = room.queue[0].id;
        room.apply("b", Act::Remove { id: three }, 202_000, |_| true);
        let id = room.current.as_ref().unwrap().id;
        room.apply("b", Act::Skip { id }, 203_000, |_| true);
        assert_eq!(keys(&room), (None, vec![]));
        assert!(!room.playing);
    }

    #[test]
    fn pause_keeps_the_position_and_old_orders_do_nothing() {
        let mut room = Room::default();
        room.apply("a", Act::Add { track: track(1) }, 1_000, |_| true);
        let id = room.current.as_ref().unwrap().id;
        room.apply("b", Act::Playing { id, playing: false, position: None }, 6_000, |_| true);
        assert_eq!((room.playing, room.position), (false, 5.0));
        room.apply("a", Act::Playing { id, playing: true, position: None }, 60_000, |_| true);
        assert_eq!(room.position_at(61_000), 6.0);
        room.apply("a", Act::Seek { id, position: 100.0 }, 62_000, |_| true);
        assert_eq!(room.position_at(62_500), 100.5);
        // Sobre un tema que ya paso, no.
        room.apply("a", Act::Seek { id: id + 7, position: 3.0 }, 62_500, |_| true);
        room.apply("a", Act::Skip { id: id + 7 }, 62_500, |_| true);
        assert_eq!((room.current.as_ref().map(|e| e.id), room.position_at(62_500)), (Some(id), 100.5));
        // Pausa donde quedo el que pauso, no donde calcula el server; y sigue de ahi.
        room.apply("b", Act::Playing { id, playing: false, position: Some(100.2) }, 62_600, |_| true);
        assert_eq!(room.position_at(70_000), 100.2);
        room.apply("b", Act::Playing { id, playing: true, position: None }, 70_000, |_| true);
        assert_eq!(room.position_at(71_000), 101.2);
    }

    #[test]
    fn a_file_the_server_lacks_is_uploaded_by_whoever_added_it_or_dropped() {
        let mut room = Room { members: vec![Member { id: "a".into(), name: "Martin".into() }], ..Default::default() };
        room.apply("a", Act::Add { track: track(1) }, 0, |_| false);
        room.apply("a", Act::Add { track: track(2) }, 0, |_| true);
        let yt = Track { url: "https://youtu.be/x".into(), ..Default::default() };
        room.apply("a", Act::Add { track: yt }, 0, |_| false);
        let missing: Vec<bool> = room.current.iter().chain(&room.queue).map(|e| e.missing).collect();
        assert_eq!(missing, [true, false, false]);
        assert_eq!(room.current.as_ref().unwrap().name, "Martin");
        // Se fue sin subirlo: nadie lo podria escuchar.
        room.members.clear();
        room.drop_orphans(5_000);
        assert_eq!(keys(&room), (Some(2), vec![0]));
    }

    #[test]
    fn a_small_difference_is_fixed_with_speed_not_jumping() {
        // A tiempo (con el ruido de la medicion): nada.
        assert_eq!(speed_for(0.05, 1.0), 1.0);
        // Atras: un poco mas rapido hasta llegar, y no a cada medicion.
        assert_eq!(speed_for(-0.2, 1.0), 1.02);
        assert_eq!(speed_for(-0.05, 1.02), 1.02);
        assert_eq!(speed_for(-0.01, 1.02), 1.0);
        // Adelante, y mucho.
        assert_eq!(speed_for(0.9, 1.0), 0.97);
        // Si se paso, vuelve a la normal.
        assert_eq!(speed_for(0.05, 1.02), 1.0);
    }
}
