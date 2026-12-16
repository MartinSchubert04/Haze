//! El reproductor: une la cola con el motor de audio y publica el estado.
//!
//! El motor lo pone cada app ([`Engine`]): mpv en escritorio, Media3 en Android. Lo que
//! pasa en el motor vuelve como [`EngineEvent`] por [`Player::on_event`].
//!
//! El estado "grande" (que suena, pausa, volumen, aleatorio...) sale por un canal
//! `watch`: lo escuchan la bandeja, el panel de medios de Windows y Home Assistant.
//! Ademas, todo cambio de estado y la posicion van al [`Listener`], que en escritorio se
//! lo pasa a las ventanas. La posicion no va al `watch` porque cambia varias veces por
//! segundo.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::{watch, Mutex};

use crate::queue::{PlayQueue, QueueEntry};
use crate::song::{Song, SongKind};

/// Lo que el reproductor le pide al motor de audio. Los comandos no esperan respuesta:
/// lo que pasa despues vuelve como [`EngineEvent`].
pub trait Engine: Send {
    /// Carga la cancion (`song.path`: archivo, URL o `content://`) desde `start`
    /// segundos, sonando o en pausa. El resto de la cancion sirve para mostrarla afuera
    /// de la app (la notificacion de Android, por ejemplo).
    fn load(&self, song: &Song, start: f64, paused: bool);
    fn set_paused(&self, paused: bool);
    fn seek(&self, seconds: f64);
    /// De 0 a 100.
    fn set_volume(&self, volume: f64);
    /// Descarga lo que haya y queda en silencio.
    fn stop(&self);
    /// Vuelve a buscar a donde mandar el audio (se conectaron los auriculares, Windows
    /// termino de levantar el audio...). Los motores que lo hacen solos no hacen nada.
    fn reopen_audio(&self) {}
    /// Velocidad (1.0 normal), sin cambiar el tono. Escuchar juntos la mueve un poco
    /// (±2%) para alcanzar a los demas sin saltar, que se escucha como un corte. Tiene
    /// que valer tambien para lo que se cargue despues.
    fn set_speed(&self, _speed: f64) {}
}

/// Lo que hizo quien usa este Haze sobre un tema de la sala ([`crate::together`]). Son
/// solo las ordenes de la persona: lo que llega de la sala se aplica sin volver a avisar,
/// y con lo propio no se avisa nada.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Playing(bool),
    Seek(f64),
    /// "Siguiente": el proximo de la cola de la sala.
    Next,
    /// Termino aca.
    Ended,
    /// Eligio algo suyo: sale de este tema de la sala (los demas siguen).
    Left,
}

const NO_AUDIO: &str = "No hay salida de audio: revisá que haya parlantes o auriculares conectados.";

/// Lo que avisa el motor de audio.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    /// Posicion en segundos.
    Position(f64),
    Duration(f64),
    Paused(bool),
    /// Cargando un stream o esperando el buffer.
    Buffering(bool),
    /// Si el motor tiene a donde mandar el audio (no hay parlantes, se desconectaron los
    /// auriculares...).
    AudioOutput(bool),
    /// El titulo que trae el archivo o el stream al cargarse.
    Title(String),
    Loaded,
    /// Termino el tema solo, sin que nadie lo cortara.
    Ended,
    Failed(String),
    /// El motor se cerro y no vuelve.
    Exited,
}

/// Quien muestra el estado: en escritorio, las ventanas.
pub trait Listener: Send {
    fn state(&self, state: &PlayerState);
    fn position(&self, position: f64, duration: f64);
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlayerState {
    pub song: Option<Arc<Song>>,
    pub playing: bool,
    /// Cargando un stream o esperando el buffer.
    pub buffering: bool,
    pub duration: f64,
    pub volume: f64,
    pub shuffle: bool,
    pub repeat: String,
    /// De donde viene lo que suena: "Todas las canciones", el nombre de una carpeta...
    pub context: String,
    /// Sube cada vez que cambia la cola, para que la pantalla de cola se refresque.
    pub queue_version: u64,
    /// Posicion al momento del ultimo cambio de estado (HA la extrapola).
    pub position: f64,
    pub error: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueView {
    pub entries: Vec<QueueEntry>,
    pub current_index: Option<usize>,
    pub context: String,
}

/// Lo que se guarda para retomar al abrir la app.
#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub context: String,
    pub entries: Vec<SessionEntry>,
    pub current: Option<usize>,
    pub position: f64,
}

#[derive(Serialize, Deserialize)]
pub struct SessionEntry {
    pub id: u64,
    pub ephemeral: bool,
    /// Los streams no estan en la biblioteca: se guardan enteros.
    pub stream: Option<Song>,
}

pub struct Player {
    listener: Box<dyn Listener>,
    engine: Option<Box<dyn Engine>>,
    queue: PlayQueue,
    /// El contexto en su orden original, para volver de aleatorio.
    original: Vec<QueueEntry>,
    next_uid: u64,
    state: PlayerState,
    position: f64,
    tx: watch::Sender<PlayerState>,
    last_pos_emit: Instant,
    errors_in_a_row: u32,
    rng: u64,
    session_path: PathBuf,
    /// Se cargo un tema pero no tiene que arrancar solo (al retomar la sesion).
    start_paused: bool,
    /// El motor logro abrir la salida de audio. Solo se sabe cuando algo suena.
    has_audio_out: bool,
    /// Segundos seguidos "sonando" sin salida de audio.
    silent_ticks: u32,
    /// Escuchando juntos: por aca salen las ordenes de la persona.
    together: Option<Box<dyn Fn(Action) + Send>>,
    /// Lo que suena vino de la sala y no esta en la cola de aca.
    shared: bool,
    /// Donde iba y si sonaba lo de aca cuando empezo lo de la sala, para volver.
    own: Option<(f64, bool)>,
    /// Aplicando lo que dijo la sala: no se avisa de vuelta.
    quiet: bool,
    /// Cuando se supo `position` (para estimarla entre un aviso del motor y el otro).
    position_at: Instant,
    /// La velocidad que se le pidio al motor (ver [`Engine::set_speed`]).
    speed: f64,
}

pub type SharedPlayer = Arc<Mutex<Player>>;

impl Player {
    pub fn new(
        listener: impl Listener + 'static,
        volume: f64,
        shuffle: bool,
        repeat: String,
        session_path: PathBuf,
    ) -> (Self, watch::Receiver<PlayerState>) {
        let state = PlayerState { volume, shuffle, repeat, ..Default::default() };
        let (tx, rx) = watch::channel(state.clone());
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e3779b97f4a7c15)
            | 1;
        (
            Self {
                listener: Box::new(listener),
                engine: None,
                queue: PlayQueue::default(),
                original: Vec::new(),
                next_uid: 1,
                state,
                position: 0.0,
                tx,
                last_pos_emit: Instant::now(),
                errors_in_a_row: 0,
                rng: seed,
                session_path,
                start_paused: false,
                has_audio_out: false,
                silent_ticks: 0,
                together: None,
                shared: false,
                own: None,
                quiet: false,
                position_at: Instant::now(),
                speed: 1.0,
            },
            rx,
        )
    }

    pub fn attach(&mut self, engine: impl Engine + 'static) {
        self.engine = Some(Box::new(engine));
    }

    pub fn state(&self) -> PlayerState {
        let mut s = self.state.clone();
        s.position = self.position;
        s
    }

    pub fn has_engine(&self) -> bool {
        self.engine.is_some()
    }

    pub fn position(&self) -> f64 {
        self.position
    }

    /// La posicion ahora mismo: la ultima que dio el motor mas lo que paso desde entonces
    /// si esta sonando (Android la manda dos veces por segundo).
    pub fn live_position(&self) -> f64 {
        if self.state.playing && !self.state.buffering {
            self.position + self.position_at.elapsed().as_secs_f64() * self.speed
        } else {
            self.position
        }
    }

    fn publish(&mut self) {
        self.state.position = self.position;
        let s = self.state.clone();
        self.listener.state(&s);
        self.tx.send_if_modified(|old| {
            if *old != s {
                *old = s;
                true
            } else {
                false
            }
        });
    }

    fn queue_changed(&mut self) {
        self.state.queue_version += 1;
        self.publish();
    }

    /// Avisa a la sala; solo sobre lo que suena de la sala.
    fn emit(&self, action: Action) {
        if self.quiet || !self.shared {
            return;
        }
        if let Some(send) = &self.together {
            send(action);
        }
    }

    fn uid(&mut self) -> u64 {
        self.next_uid += 1;
        self.next_uid
    }

    fn random(&mut self) -> u64 {
        // xorshift64: alcanza para mezclar una lista.
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        self.rng
    }

    fn shuffled(&mut self, mut v: Vec<QueueEntry>) -> Vec<QueueEntry> {
        for i in (1..v.len()).rev() {
            let j = (self.random() % (i as u64 + 1)) as usize;
            v.swap(i, j);
        }
        v
    }

    /// Carga en el motor la entrada actual de la cola.
    fn load_current(&mut self, start: f64) {
        self.set_speed(1.0);
        if self.shared {
            self.emit(Action::Left);
            self.shared = false;
            self.own = None;
        }
        let Some(entry) = self.queue.current().cloned() else {
            self.state.song = None;
            self.state.playing = false;
            if let Some(e) = &self.engine {
                e.stop();
            }
            self.queue_changed();
            return;
        };
        self.position = start;
        self.state.duration = entry.song.duration_ms as f64 / 1000.0;
        self.state.song = Some(entry.song.clone());
        self.state.error = None;
        self.state.buffering = entry.song.kind == SongKind::Stream;
        if let Some(e) = &self.engine {
            e.load(&entry.song, start, self.start_paused);
        }
        self.state.playing = !self.start_paused;
        self.start_paused = false;
        self.queue_changed();
        self.save_session();
    }

    // ---------------------------------------------------------------- comandos

    /// Arranca un contexto nuevo (una carpeta, la lista completa, resultados de YouTube).
    pub fn play_context(&mut self, songs: Vec<Arc<Song>>, start: usize, context: String) {
        if songs.is_empty() {
            return;
        }
        let base = self.next_uid + 1;
        self.next_uid += songs.len() as u64 + 1;
        let entries: Vec<QueueEntry> = songs
            .into_iter()
            .enumerate()
            .map(|(i, song)| QueueEntry { uid: base + i as u64, song, ephemeral: false })
            .collect();
        let start = start.min(entries.len() - 1);
        self.original = entries.clone();
        let (order, start) = if self.state.shuffle {
            // La elegida arranca primero y el resto se mezcla detras.
            let chosen = entries[start].clone();
            let rest: Vec<_> = entries.into_iter().filter(|e| e.uid != chosen.uid).collect();
            let mut order = vec![chosen];
            order.extend(self.shuffled(rest));
            (order, 0)
        } else {
            (entries, start)
        };
        self.queue = self.queue.replacing_context(order, start);
        self.state.context = context;
        self.errors_in_a_row = 0;
        self.load_current(0.0);
    }

    /// Arranca `songs` desde un tema al azar, aunque estuviera en pausa. Si hay otro, no
    /// repite el que ya sonaba.
    pub fn play_random(&mut self, songs: Vec<Arc<Song>>, context: String) {
        if songs.is_empty() {
            return;
        }
        let n = songs.len() as u64;
        let mut i = (self.random() % n) as usize;
        let current = self.state.song.as_ref().map(|s| s.id);
        if n > 1 && Some(songs[i].id) == current {
            i = (i + 1 + (self.random() % (n - 1)) as usize) % n as usize;
        }
        self.play_context(songs, i, context);
    }

    pub fn toggle(&mut self) {
        if self.state.song.is_none() {
            return;
        }
        self.set_paused(self.state.playing);
    }

    pub fn set_paused(&mut self, paused: bool) {
        if let Some(e) = &self.engine {
            // Si el motor quedo parado (fin de la lista), "play" vuelve a cargar el tema.
            if !paused && !self.state.playing && self.position == 0.0 {
                let song = if self.shared { self.state.song.clone() } else { self.queue.current().map(|e| e.song.clone()) };
                if let Some(song) = song {
                    e.load(&song, 0.0, false);
                }
            } else {
                e.set_paused(paused);
            }
        }
        self.state.playing = !paused;
        self.publish();
        if paused {
            self.save_session();
        }
        self.emit(Action::Playing(!paused));
    }

    pub fn next(&mut self) {
        if self.shared && self.together.is_some() {
            return self.emit(Action::Next);
        }
        if self.shared {
            // Ya fuera de la sala: vuelve lo de aca.
            return self.leave_shared();
        }
        self.advance(true);
    }

    /// Pasados 3 segundos, "anterior" vuelve al principio del tema.
    pub fn previous(&mut self) {
        // Lo de la sala no tiene anterior: vuelve al principio (para todos).
        if self.position > 3.0 || self.shared {
            self.seek(0.0);
            return;
        }
        let Some(cur) = self.queue.current_index else { return };
        if cur == 0 {
            self.seek(0.0);
            return;
        }
        self.queue = self.queue.move_to_index(cur - 1);
        self.load_current(0.0);
    }

    fn advance(&mut self, manual: bool) {
        let Some(cur) = self.queue.current_index else { return };
        if !manual && self.state.repeat == "one" {
            self.load_current(0.0);
            return;
        }
        if cur + 1 < self.queue.entries.len() {
            self.queue = self.queue.move_to_index(cur + 1);
            self.load_current(0.0);
        } else if self.state.repeat != "off" || manual {
            self.queue = self.queue.move_to_index(0);
            if !manual && self.state.shuffle {
                // Otra vuelta mezclada, como en la app de Android.
                let ctx = self.queue.context_entries();
                let order = self.shuffled(ctx);
                self.queue = self.queue.with_context_order(order);
                self.queue = self.queue.move_to_index(0);
            }
            self.load_current(0.0);
        } else {
            // Fin de la lista: queda la ultima cargada, parada al principio.
            self.state.playing = false;
            self.position = 0.0;
            self.publish();
        }
    }

    pub fn seek(&mut self, seconds: f64) {
        let seconds = seconds.max(0.0);
        if let Some(e) = &self.engine {
            e.seek(seconds);
        }
        self.position = seconds;
        self.position_at = Instant::now();
        self.emit_position(true);
        self.publish();
        self.emit(Action::Seek(seconds));
    }

    pub fn set_volume(&mut self, v: f64) {
        let v = v.clamp(0.0, 100.0);
        if let Some(e) = &self.engine {
            e.set_volume(v);
        }
        self.state.volume = v;
        self.publish();
    }

    pub fn set_shuffle(&mut self, on: bool) {
        if on == self.state.shuffle {
            return;
        }
        self.state.shuffle = on;
        let order = if on {
            let ctx = self.queue.context_entries();
            self.shuffled(ctx)
        } else {
            let alive: std::collections::HashSet<u64> = self.queue.entries.iter().map(|e| e.uid).collect();
            self.original.iter().filter(|e| alive.contains(&e.uid)).cloned().collect()
        };
        self.queue = self.queue.with_context_order(order);
        self.queue_changed();
    }

    pub fn set_repeat(&mut self, mode: String) {
        self.state.repeat = match mode.as_str() {
            "off" | "one" => mode,
            _ => "all".into(),
        };
        self.publish();
    }

    pub fn play_next(&mut self, song: Arc<Song>) {
        let was_empty = self.queue.current().is_none();
        let uid = self.uid();
        self.queue = self.queue.play_next(song, uid);
        if was_empty {
            self.load_current(0.0);
        } else {
            self.queue_changed();
        }
    }

    /// Suena ya, sin reemplazar la cola: entra como encolada a mano y, al terminar, sigue
    /// lo que venia.
    pub fn play_now(&mut self, song: Arc<Song>) {
        let uid = self.uid();
        self.queue = self.queue.play_next(song, uid);
        if let Some(i) = self.queue.entries.iter().position(|e| e.uid == uid) {
            self.queue = self.queue.move_to_index(i);
        }
        self.errors_in_a_row = 0;
        self.load_current(0.0);
    }

    pub fn add_to_queue(&mut self, song: Arc<Song>) {
        let was_empty = self.queue.current().is_none();
        let uid = self.uid();
        self.queue = self.queue.add_to_queue(song, uid);
        if was_empty {
            self.load_current(0.0);
        } else {
            self.queue_changed();
        }
    }

    pub fn jump(&mut self, index: usize) {
        self.queue = self.queue.move_to_index(index);
        self.load_current(0.0);
    }

    /// Salta a la entrada con ese uid; si ya no esta en la cola, no hace nada.
    pub fn jump_uid(&mut self, uid: u64) {
        if let Some(i) = self.queue.entries.iter().position(|e| e.uid == uid) {
            self.jump(i);
        }
    }

    pub fn remove(&mut self, index: usize) {
        let removing_current = self.queue.current_index == Some(index);
        self.queue = self.queue.remove_at(index);
        if removing_current {
            self.load_current(0.0);
        } else {
            self.queue_changed();
        }
    }

    pub fn move_entry(&mut self, from: usize, to: usize) {
        self.queue = self.queue.move_entry(from, to);
        self.queue_changed();
    }

    pub fn clear_queue(&mut self) {
        self.queue = self.queue.clear_ephemeral();
        self.queue_changed();
    }

    pub fn queue_view(&self) -> QueueView {
        QueueView {
            entries: self.queue.entries.clone(),
            current_index: self.queue.current_index,
            context: self.state.context.clone(),
        }
    }

    // ---------------------------------------------------------------- eventos del motor

    fn emit_position(&mut self, force: bool) {
        if force || self.last_pos_emit.elapsed() >= Duration::from_millis(400) {
            self.last_pos_emit = Instant::now();
            self.listener.position(self.position, self.state.duration);
        }
    }

    pub fn on_event(&mut self, ev: EngineEvent) {
        match ev {
            EngineEvent::Position(p) => {
                self.position = p;
                self.position_at = Instant::now();
                self.emit_position(false);
            }
            EngineEvent::Duration(d) => {
                if (d - self.state.duration).abs() > 0.5 {
                    self.state.duration = d;
                    self.publish();
                }
            }
            EngineEvent::Paused(p) => {
                // Solo importa si hay algo cargado; un motor parado puede decir que no
                // esta en pausa.
                if self.state.song.is_some() && self.state.playing == p {
                    self.state.playing = !p;
                    self.publish();
                    // Pausado desde afuera de la app (la notificacion, los auriculares, una
                    // llamada): tambien es de la persona. Lo que pidio la sala ya dejo el
                    // estado asi, y no llega aca.
                    self.emit(Action::Playing(!p));
                }
            }
            EngineEvent::Buffering(b) => {
                if b != self.state.buffering {
                    self.state.buffering = b;
                    self.publish();
                }
            }
            EngineEvent::AudioOutput(ok) => {
                self.has_audio_out = ok;
                if ok && self.state.error.as_deref() == Some(NO_AUDIO) {
                    self.state.error = None;
                    self.publish();
                }
            }
            EngineEvent::Title(t) => {
                // Los streams traen el titulo real recien al cargar.
                if let Some(song) = self.state.song.clone() {
                    if song.kind == SongKind::Stream && song.title.is_empty() && !t.is_empty() {
                        let mut s = (*song).clone();
                        s.title = t;
                        self.state.song = Some(Arc::new(s));
                        self.publish();
                    }
                }
            }
            EngineEvent::Loaded => {
                self.errors_in_a_row = 0;
                self.state.buffering = false;
                self.publish();
            }
            EngineEvent::Ended => {
                if self.shared && self.together.is_some() {
                    // Lo que sigue lo dice la sala (ver `together`).
                    self.state.playing = false;
                    self.publish();
                    self.emit(Action::Ended);
                } else if self.shared {
                    self.leave_shared();
                } else {
                    self.advance(false);
                }
            }
            EngineEvent::Failed(error) => {
                let title = self.state.song.as_ref().map(|s| s.title.clone()).unwrap_or_default();
                self.state.error = Some(format!("No se pudo reproducir \"{title}\": {error}"));
                self.state.buffering = false;
                self.errors_in_a_row += 1;
                if self.shared {
                    // Lo de la sala no se saltea solo: se sigue con el proximo que llegue.
                    self.state.playing = false;
                    self.publish();
                } else if self.errors_in_a_row < 3 {
                    self.advance(false);
                } else {
                    self.state.playing = false;
                    self.publish();
                }
            }
            EngineEvent::Exited => {
                self.engine = None;
                self.state.playing = false;
                self.state.error = Some("El motor de audio se cerro. Reabri la app.".into());
                self.publish();
            }
        }
    }

    /// Cada segundo: si hace rato que deberia sonar y el motor no tiene salida de audio
    /// (no hay parlantes, o se desconectaron los auriculares), se avisa una vez y se le
    /// pide al motor que reintente cada tanto. mpv no reintenta solo: si al arrancar el
    /// audio todavia no estaba listo (Windows recien prendido, auriculares inalambricos
    /// conectandose) quedaba sonando mudo para siempre.
    pub fn check_audio(&mut self) {
        let silent = self.state.playing && !self.state.buffering && self.state.song.is_some() && !self.has_audio_out;
        self.silent_ticks = if silent { self.silent_ticks + 1 } else { 0 };
        if self.silent_ticks == 3 {
            self.state.error = Some(NO_AUDIO.into());
            self.publish();
        }
        if self.silent_ticks > 0 && self.silent_ticks % 5 == 0 {
            if let Some(e) = &self.engine {
                e.reopen_audio();
            }
        }
    }

    // ---------------------------------------------------------------- juntos

    /// Prende (con el canal por donde salen las ordenes) o apaga escuchar juntos. Al
    /// apagarlo, lo que sonaba de la sala sigue hasta que termina y despues vuelve lo de
    /// aca.
    pub fn set_together(&mut self, send: Option<Box<dyn Fn(Action) + Send>>) {
        if send.is_none() {
            self.set_speed(1.0);
        }
        self.together = send;
    }

    /// Cambia la velocidad un poco para alcanzar a la sala (ver [`Engine::set_speed`]).
    pub fn set_speed(&mut self, speed: f64) {
        let speed = speed.clamp(0.9, 1.1);
        if (speed - self.speed).abs() < 0.0005 {
            return;
        }
        // Lo que sono hasta aca fue a la velocidad de antes.
        self.position = self.live_position();
        self.position_at = Instant::now();
        self.speed = speed;
        if let Some(e) = &self.engine {
            e.set_speed(speed);
        }
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Lo que suena es de la sala.
    pub fn is_shared(&self) -> bool {
        self.shared
    }

    /// Suena un tema de la sala, sin tocar la cola de aca (se vuelve con
    /// [`Player::leave_shared`]).
    pub fn play_shared(&mut self, song: Arc<Song>, position: f64, playing: bool) {
        self.set_speed(1.0);
        if !self.shared {
            self.own = Some((self.live_position(), self.state.playing));
        }
        self.shared = true;
        self.position = position.max(0.0);
        self.position_at = Instant::now();
        self.state.duration = song.duration_ms as f64 / 1000.0;
        self.state.error = None;
        self.state.buffering = true;
        if let Some(e) = &self.engine {
            e.load(&song, self.position, !playing);
        }
        self.state.song = Some(song);
        self.state.playing = playing;
        self.publish();
    }

    /// Se termino lo de la sala: vuelve lo de aca donde estaba, sonando o en pausa como
    /// estaba.
    pub fn leave_shared(&mut self) {
        if !self.shared {
            return;
        }
        self.shared = false;
        let (position, playing) = self.own.take().unwrap_or((0.0, false));
        if self.queue.current().is_some() {
            self.start_paused = !playing;
            self.load_current(position);
        } else {
            self.state.song = None;
            self.state.playing = false;
            self.position = 0.0;
            if let Some(e) = &self.engine {
                e.stop();
            }
            self.publish();
        }
    }

    /// Pausa o sigue porque lo dijo la sala.
    pub fn apply_playing(&mut self, playing: bool) {
        self.quiet = true;
        self.set_paused(!playing);
        self.quiet = false;
    }

    /// Salta a donde va la sala.
    pub fn apply_seek(&mut self, seconds: f64) {
        self.quiet = true;
        self.seek(seconds);
        self.quiet = false;
    }

    // ---------------------------------------------------------------- sesion

    pub fn save_session(&self) {
        let session = Session {
            context: self.state.context.clone(),
            entries: self
                .queue
                .entries
                .iter()
                .map(|e| SessionEntry {
                    id: e.song.id,
                    ephemeral: e.ephemeral,
                    stream: (e.song.kind == SongKind::Stream).then(|| (*e.song).clone()),
                })
                .collect(),
            current: self.queue.current_index,
            // Lo de la sala no es de esta cola: se guarda donde iba lo de aca.
            position: if self.shared { self.own.map_or(0.0, |o| o.0) } else { self.position },
        };
        if let Ok(json) = serde_json::to_vec(&session) {
            let _ = std::fs::write(&self.session_path, json);
        }
    }

    /// Retoma la sesion anterior, en pausa.
    pub fn restore(&mut self, lookup: impl Fn(u64) -> Option<Arc<Song>>) {
        let Some(session) = std::fs::read(&self.session_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Session>(&b).ok())
        else {
            return;
        };
        let mut entries = Vec::new();
        let mut current = None;
        for (i, e) in session.entries.into_iter().enumerate() {
            let song = match e.stream {
                Some(s) => Some(Arc::new(s)),
                None => lookup(e.id),
            };
            // Lo que se borro del disco desde la ultima vez se saltea.
            if let Some(song) = song {
                if session.current == Some(i) {
                    current = Some(entries.len());
                }
                let uid = self.uid();
                entries.push(QueueEntry { uid, song, ephemeral: e.ephemeral });
            }
        }
        if entries.is_empty() {
            return;
        }
        self.original = entries.iter().filter(|e| !e.ephemeral).cloned().collect();
        self.queue = PlayQueue { current_index: Some(current.unwrap_or(0)), entries };
        self.state.context = session.context;
        self.start_paused = true;
        let pos = if current.is_some() { session.position } else { 0.0 };
        self.load_current(pos);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as StdMutex;

    use super::*;

    /// Motor de mentira: anota cada comando para poder comparar.
    #[derive(Clone, Default)]
    struct Log(Arc<StdMutex<Vec<String>>>);

    impl Log {
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }

    impl Engine for Log {
        fn load(&self, song: &Song, start: f64, paused: bool) {
            self.0.lock().unwrap().push(format!("load {} {start} {paused}", song.path));
        }
        fn set_paused(&self, paused: bool) {
            self.0.lock().unwrap().push(format!("pause {paused}"));
        }
        fn seek(&self, seconds: f64) {
            self.0.lock().unwrap().push(format!("seek {seconds}"));
        }
        fn set_volume(&self, volume: f64) {
            self.0.lock().unwrap().push(format!("volume {volume}"));
        }
        fn stop(&self) {
            self.0.lock().unwrap().push("stop".into());
        }
        fn reopen_audio(&self) {
            self.0.lock().unwrap().push("reopen audio".into());
        }
    }

    struct Quiet;

    impl Listener for Quiet {
        fn state(&self, _: &PlayerState) {}
        fn position(&self, _: f64, _: f64) {}
    }

    fn song(n: u64) -> Arc<Song> {
        Arc::new(Song {
            id: n,
            path: format!("/m/{n}.mp3"),
            title: format!("t{n}"),
            artist: String::new(),
            album: String::new(),
            duration_ms: 1000,
            mtime: 0,
            folder: "/m".into(),
            kind: SongKind::Local,
            thumb: None,
            has_cover: false,
            file: 0,
        })
    }

    fn player(repeat: &str) -> (Player, Log, watch::Receiver<PlayerState>) {
        player_with_session(repeat, &format!("{repeat}-{:?}", std::thread::current().id()))
    }

    /// Los tests corren en paralelo: cada uno guarda su sesion en otro archivo.
    fn player_with_session(repeat: &str, name: &str) -> (Player, Log, watch::Receiver<PlayerState>) {
        let session = std::env::temp_dir().join(format!("haze-core-test-{}-{name}.json", std::process::id()));
        let (mut p, rx) = Player::new(Quiet, 70.0, false, repeat.into(), session);
        let log = Log::default();
        p.attach(log.clone());
        (p, log, rx)
    }

    fn playing(p: &Player) -> Option<u64> {
        p.state().song.map(|s| s.id)
    }

    #[test]
    fn play_context_loads_the_chosen_song() {
        let (mut p, log, rx) = player("all");
        p.play_context((1..=3).map(song).collect(), 1, "Carpeta".into());
        assert_eq!(log.take(), vec!["load /m/2.mp3 0 false"]);
        assert_eq!(playing(&p), Some(2));
        assert!(rx.borrow().playing);
        assert_eq!(rx.borrow().context, "Carpeta");
    }

    #[test]
    fn play_random_plays_even_when_paused_and_never_repeats_the_current_song() {
        let (mut p, _log, rx) = player("all");
        p.play_context((1..=3).map(song).collect(), 0, String::new());
        p.set_paused(true);
        for _ in 0..50 {
            let before = playing(&p);
            p.play_random((1..=3).map(song).collect(), "Todas".into());
            assert_ne!(playing(&p), before);
            assert!(rx.borrow().playing);
        }
        // Con un solo tema no hay otro para elegir: vuelve a sonar ese.
        p.play_random(vec![song(1)], String::new());
        assert_eq!(playing(&p), Some(1));
    }

    #[test]
    fn without_audio_output_it_warns_retries_and_clears_the_warning_when_it_comes_back() {
        let (mut p, log, rx) = player("all");
        p.play_context((1..=3).map(song).collect(), 0, String::new());
        p.on_event(EngineEvent::AudioOutput(false));
        log.take();
        for _ in 0..10 {
            p.check_audio();
        }
        assert_eq!(rx.borrow().error.as_deref(), Some(NO_AUDIO));
        assert_eq!(log.take(), vec!["reopen audio", "reopen audio"]);
        p.on_event(EngineEvent::AudioOutput(true));
        assert_eq!(rx.borrow().error, None);
        p.check_audio();
        assert!(log.take().is_empty());
    }

    #[test]
    fn ended_advances_and_stops_at_the_end_without_repeat() {
        let (mut p, log, _rx) = player("off");
        p.play_context((1..=2).map(song).collect(), 0, String::new());
        p.on_event(EngineEvent::Ended);
        assert_eq!(playing(&p), Some(2));
        log.take();
        p.on_event(EngineEvent::Ended);
        assert!(log.take().is_empty());
        assert!(!p.state().playing);
        // "play" despues del final vuelve a cargar el tema.
        p.set_paused(false);
        assert_eq!(log.take(), vec!["load /m/2.mp3 0 false"]);
    }

    #[test]
    fn repeat_one_reloads_the_same_song() {
        let (mut p, log, _rx) = player("one");
        p.play_context((1..=2).map(song).collect(), 0, String::new());
        log.take();
        p.on_event(EngineEvent::Ended);
        assert_eq!(log.take(), vec!["load /m/1.mp3 0 false"]);
        // A mano sí pasa a la siguiente.
        p.next();
        assert_eq!(playing(&p), Some(2));
    }

    #[test]
    fn play_now_plays_without_replacing_the_queue() {
        let (mut p, _log, rx) = player("all");
        p.play_context((1..=3).map(song).collect(), 0, "Carpeta".into());
        p.play_now(song(10));
        assert_eq!(playing(&p), Some(10));
        assert_eq!(rx.borrow().context, "Carpeta");
        let ids: Vec<_> = p.queue_view().entries.iter().map(|e| e.song.id).collect();
        assert_eq!(ids, vec![1, 10, 2, 3]);
        p.next();
        assert_eq!(playing(&p), Some(2));
        // Sobre una cola vacia, queda sola.
        let (mut p, _log, _rx) = player("all");
        p.play_now(song(5));
        assert_eq!(playing(&p), Some(5));
    }

    #[test]
    fn previous_restarts_after_three_seconds() {
        let (mut p, log, _rx) = player("all");
        p.play_context((1..=2).map(song).collect(), 1, String::new());
        p.on_event(EngineEvent::Position(10.0));
        log.take();
        p.previous();
        assert_eq!(log.take(), vec!["seek 0"]);
        p.previous();
        assert_eq!(playing(&p), Some(1));
    }

    #[test]
    fn three_errors_in_a_row_stop() {
        let (mut p, _log, _rx) = player("all");
        p.play_context((1..=5).map(song).collect(), 0, String::new());
        p.on_event(EngineEvent::Failed("x".into()));
        p.on_event(EngineEvent::Failed("x".into()));
        assert!(p.state().playing);
        p.on_event(EngineEvent::Failed("x".into()));
        assert!(!p.state().playing);
        assert!(p.state().error.unwrap().contains("t3"));
    }

    #[test]
    fn session_round_trip_resumes_paused() {
        let (mut p, _log, _rx) = player_with_session("all", "session");
        p.play_context((1..=3).map(song).collect(), 1, "Todas".into());
        p.on_event(EngineEvent::Position(42.0));
        p.save_session();

        let (mut q, log, _rx) = player_with_session("all", "session");
        q.restore(|id| Some(song(id)));
        assert_eq!(log.take(), vec!["load /m/2.mp3 42 true"]);
        assert_eq!(playing(&q), Some(2));
        assert!(!q.state().playing);
        assert_eq!(q.state().context, "Todas");
        let _ = std::fs::remove_file(&q.session_path);
    }

    fn together(p: &mut Player) -> Arc<StdMutex<Vec<Action>>> {
        let sent = Arc::new(StdMutex::new(Vec::new()));
        let s = sent.clone();
        p.set_together(Some(Box::new(move |a| s.lock().unwrap().push(a))));
        sent
    }

    #[test]
    fn a_song_from_the_room_interrupts_and_then_everything_goes_back_as_it_was() {
        let (mut p, log, _rx) = player("all");
        let sent = together(&mut p);
        p.play_context((1..=3).map(song).collect(), 1, String::new());
        p.seek(40.0);
        // Con lo de aca no se avisa nada a la sala.
        assert!(sent.lock().unwrap().is_empty());
        log.take();

        p.play_shared(song(9), 12.0, true);
        p.apply_playing(false);
        p.apply_seek(20.0);
        assert_eq!(log.take(), vec!["load /m/9.mp3 12 false", "pause true", "seek 20"]);
        assert!(sent.lock().unwrap().is_empty(), "lo de la sala no vuelve a la sala");
        assert_eq!(p.queue_view().current_index, Some(1));

        // Lo que hace la persona sobre lo de la sala si va a la sala.
        p.set_paused(false);
        p.seek(30.0);
        p.next();
        p.previous();
        assert_eq!(playing(&p), Some(9));
        p.on_event(EngineEvent::Ended);
        assert_eq!(playing(&p), Some(9));
        assert!(!p.state().playing);
        assert_eq!(
            std::mem::take(&mut *sent.lock().unwrap()),
            vec![Action::Playing(true), Action::Seek(30.0), Action::Next, Action::Seek(0.0), Action::Ended]
        );

        // Se termino la cola de la sala: vuelve lo de aca donde estaba, sonando.
        log.take();
        p.leave_shared();
        assert_eq!(playing(&p), Some(2));
        assert!(p.state().playing);
        // (40 y lo poco que siguio sonando antes de que empezara lo de la sala)
        let log = log.take();
        assert!(log.len() == 1 && log[0].starts_with("load /m/2.mp3 40") && log[0].ends_with("false"), "{log:?}");
        assert!(sent.lock().unwrap().is_empty());
    }

    #[test]
    fn choosing_something_of_your_own_leaves_the_room_song() {
        let (mut p, _log, _rx) = player("all");
        let sent = together(&mut p);
        p.play_context((1..=3).map(song).collect(), 0, String::new());
        p.set_paused(true);
        p.play_shared(song(9), 0.0, true);
        p.jump(2);
        assert_eq!(sent.lock().unwrap().pop(), Some(Action::Left));
        assert_eq!(playing(&p), Some(3));
        assert!(!p.is_shared());

        // Ya fuera de la sala, lo de la sala sigue hasta el final y vuelve lo de aca.
        p.play_shared(song(9), 0.0, true);
        p.set_together(None);
        p.on_event(EngineEvent::Ended);
        assert_eq!(playing(&p), Some(3));
    }
}
