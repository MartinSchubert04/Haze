//! Escuchar juntos contra un server de verdad (`apps/server`). No corre con `cargo test`:
//!
//! ```text
//! MUSIC_DIR=<vacia> DATA_DIR=<temp> HAZE_WEB_PORT=17790 HAZE_TOGETHER_PORT=17791 cargo run -p haze-bot
//! HAZE_TOGETHER_TEST=127.0.0.1:17791 cargo test -p haze-core --features sync --test together_e2e -- --ignored
//! ```
#![cfg(feature = "sync")]

use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use haze_core::player::{Engine, Listener, Player, PlayerState};
use haze_core::song::{file_key, id_for, Song, SongKind};
use haze_core::together::{self, Host, Status};

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<String>>>);

impl Log {
    fn has(&self, f: impl Fn(&str) -> bool) -> bool {
        self.0.lock().unwrap().iter().any(|l| f(l))
    }
}

impl Engine for Log {
    fn load(&self, song: &Song, start: f64, paused: bool) {
        self.0.lock().unwrap().push(format!("load {} {start:.0} {paused}", song.path));
    }
    fn set_paused(&self, paused: bool) {
        self.0.lock().unwrap().push(format!("pause {paused}"));
    }
    fn seek(&self, seconds: f64) {
        self.0.lock().unwrap().push(format!("seek {seconds:.0}"));
    }
    fn set_volume(&self, _: f64) {}
    fn stop(&self) {}
}

struct Quiet;

impl Listener for Quiet {
    fn state(&self, _: &PlayerState) {}
    fn position(&self, _: f64, _: f64) {}
}

struct Fake {
    songs: Vec<Song>,
    status: Arc<Mutex<Status>>,
}

impl Host for Fake {
    fn local(&self, key: u64) -> Option<Song> {
        self.songs.iter().find(|s| s.file_key() == key).cloned()
    }
    fn open(&self, song: &Song) -> Option<(Box<dyn Read + Send>, u64, String)> {
        let f = std::fs::File::open(&song.path).ok()?;
        let n = f.metadata().ok()?.len();
        Some((Box::new(f), n, "mp3".into()))
    }
    fn status(&self, status: &Status) {
        *self.status.lock().unwrap() = status.clone();
    }
}

fn player(name: &str) -> (haze_core::player::SharedPlayer, Log) {
    let session = std::env::temp_dir().join(format!("haze-e2e-{name}-{}.json", std::process::id()));
    let (mut p, _rx) = Player::new(Quiet, 70.0, false, "all".into(), session);
    let log = Log::default();
    p.attach(log.clone());
    (Arc::new(tokio::sync::Mutex::new(p)), log)
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < until, "no paso: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn song(path: &str, size: u64) -> Song {
    let name = path.rsplit('/').next().unwrap();
    Song {
        id: id_for(path),
        path: path.into(),
        title: name.into(),
        artist: "x".into(),
        album: String::new(),
        duration_ms: 240_000,
        mtime: 0,
        folder: String::new(),
        kind: SongKind::Local,
        thumb: None,
        has_cover: false,
        file: file_key(name, size),
    }
}

#[test]
#[ignore]
fn two_players_listen_together() {
    let server = std::env::var("HAZE_TOGETHER_TEST").expect("HAZE_TOGETHER_TEST");
    let base = together::servers(&server).remove(0);

    // Un tema que tiene solo A (el server no).
    let dir = std::env::temp_dir().join(format!("haze-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let bytes: Vec<u8> = (0..3_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
    let path = dir.join("solo de a.mp3");
    std::fs::write(&path, &bytes).unwrap();
    let a_song = song(&path.to_string_lossy().replace('\\', "/"), bytes.len() as u64);
    let yt = Song {
        id: id_for("https://www.youtube.com/watch?v=e2e"),
        path: "https://www.youtube.com/watch?v=e2e".into(),
        kind: SongKind::Stream,
        file: 0,
        ..a_song.clone()
    };

    let mine = song("/b/propio.mp3", 1234);
    let own_a = song("/a/propio.mp3", 99);

    let (pa, la) = player("a");
    let (pb, lb) = player("b");
    pa.blocking_lock().play_context(vec![Arc::new(own_a.clone())], 0, "A".into());
    pb.blocking_lock().play_context(vec![Arc::new(mine.clone())], 0, "B".into());
    pb.blocking_lock().seek(30.0);

    let sa = Arc::new(Mutex::new(Status::default()));
    let sb = Arc::new(Mutex::new(Status::default()));
    let a = together::start(&server, "Martin", pa.clone(), Fake { songs: vec![a_song.clone()], status: sa.clone() });
    let b = together::start(&server, "Machu", pb.clone(), Fake { songs: vec![], status: sb.clone() });
    wait("A ve a B", || sa.lock().unwrap().members == ["Machu"]);
    wait("B ve a A", || sb.lock().unwrap().members == ["Martin"]);
    // Entrar no cambia nada: cada uno con lo suyo.
    std::thread::sleep(Duration::from_millis(500));
    assert!(!lb.has(|l| l.contains("/together/audio/")));
    assert!(!pa.blocking_lock().is_shared() && !pb.blocking_lock().is_shared());

    // A agrega a la cola de la sala un tema que solo tiene A: suena ya para los dos (B
    // desde el server, mientras A lo sube); despues el de YouTube.
    a.add(&a_song).unwrap();
    a.add(&yt).unwrap();
    let url = format!("{base}/together/audio/{}", a_song.file_key());
    wait("B carga el tema de A", || lb.has(|l| l.starts_with(&format!("load {url} "))));
    wait("A tambien (del disco)", || la.has(|l| l.starts_with(&format!("load {} ", a_song.path))));
    wait("la cola de la sala", || sb.lock().unwrap().queue.len() == 1 && sb.lock().unwrap().current.as_ref().is_some_and(|c| c.by == "Martin" && !c.mine));

    let agent = ureq::agent();
    let mut got = Vec::new();
    agent.get(&url).call().unwrap().into_body().into_reader().read_to_end(&mut got).unwrap();
    assert!(got == bytes, "el audio llega tal cual ({} de {} bytes)", got.len(), bytes.len());
    let mut part = Vec::new();
    let resp = agent.get(&url).header("Range", "bytes=1000-1999").call().unwrap();
    assert_eq!(resp.status(), 206);
    resp.into_body().into_reader().read_to_end(&mut part).unwrap();
    assert!(part == bytes[1000..2000]);

    // Los motores avisan que cargaron (el de mentira no lo hace solo).
    pa.blocking_lock().on_event(haze_core::player::EngineEvent::Loaded);
    pb.blocking_lock().on_event(haze_core::player::EngineEvent::Loaded);

    // Lo que hace B sobre lo de la sala le pasa a A.
    pb.blocking_lock().set_paused(true);
    wait("A pausa", || la.has(|l| l == "pause true"));
    pb.blocking_lock().seek(50.0);
    wait("A adelanta", || la.has(|l| l == "seek 50"));
    pb.blocking_lock().set_paused(false);
    wait("A sigue", || la.has(|l| l == "pause false"));

    // Termina en A (y B un poco despues): sigue el proximo de la cola, una sola vez.
    pa.blocking_lock().on_event(haze_core::player::EngineEvent::Ended);
    pb.blocking_lock().on_event(haze_core::player::EngineEvent::Ended);
    wait("A pasa al de YouTube", || la.has(|l| l.starts_with("load https://www.youtube.com/watch?v=e2e 0")));
    wait("B tambien", || lb.has(|l| l.starts_with("load https://www.youtube.com/watch?v=e2e")));
    wait("ya no queda cola", || sb.lock().unwrap().queue.is_empty());

    // "Siguiente" en B con la cola vacia: cada uno vuelve a lo suyo, B donde estaba.
    pb.blocking_lock().next();
    // (30 y lo que siguio sonando hasta que empezo lo de la sala, sonando como estaba)
    wait("B vuelve a lo suyo", || {
        lb.has(|l| {
            let p: Option<f64> = l.strip_prefix("load /b/propio.mp3 ").and_then(|r| r.strip_suffix(" false")).and_then(|n| n.parse().ok());
            p.is_some_and(|p| (30.0..40.0).contains(&p))
        })
    });
    wait("A tambien", || !pa.blocking_lock().is_shared());
    assert_eq!(pa.blocking_lock().state().song.map(|s| s.path.clone()), Some(own_a.path.clone()));

    // A se va: B queda solo.
    a.stop();
    wait("B ve que A se fue", || sb.lock().unwrap().members.is_empty());
    b.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Un motor como ExoPlayer: cargar o saltar lo deja `LAG` sin avanzar (rearma el buffer).
#[derive(Clone)]
struct Sim(Arc<Mutex<SimState>>);

struct SimState {
    speed: f64,
    base: f64,
    at: Instant,
    paused: bool,
    loaded: bool,
    log: Vec<String>,
}

const LAG: Duration = Duration::from_millis(800);

impl Sim {
    fn new() -> Self {
        Sim(Arc::new(Mutex::new(SimState { speed: 1.0, base: 0.0, at: Instant::now(), paused: true, loaded: true, log: Vec::new() })))
    }
    fn position(s: &SimState) -> f64 {
        if s.paused {
            return s.base;
        }
        let since = s.at.elapsed().saturating_sub(LAG);
        s.base + since.as_secs_f64() * s.speed
    }
    fn count(&self, what: &str) -> usize {
        self.0.lock().unwrap().log.iter().filter(|l| l.starts_with(what)).count()
    }
}

impl Engine for Sim {
    fn load(&self, song: &Song, start: f64, paused: bool) {
        let mut s = self.0.lock().unwrap();
        s.log.push(format!("load {}", song.path));
        (s.base, s.at, s.paused, s.loaded) = (start, Instant::now(), paused, false);
    }
    fn set_paused(&self, paused: bool) {
        let mut s = self.0.lock().unwrap();
        s.base = Sim::position(&s);
        s.at = Instant::now() - LAG;
        s.paused = paused;
        s.log.push(format!("pause {paused}"));
    }
    fn seek(&self, seconds: f64) {
        let mut s = self.0.lock().unwrap();
        s.log.push(format!("seek {seconds:.2}"));
        (s.base, s.at) = (seconds, Instant::now());
    }
    fn set_volume(&self, _: f64) {}
    fn stop(&self) {}
    fn set_speed(&self, speed: f64) {
        let mut s = self.0.lock().unwrap();
        // Lo que sono hasta aca, a la velocidad de antes (sin el corte de un salto).
        let pos = Sim::position(&s);
        s.base = pos;
        s.at = Instant::now() - LAG;
        s.speed = speed;
        s.log.push(format!("speed {speed:.4}"));
    }
}

/// Avisa la posicion dos veces por segundo, como la app de Android.
fn tick(p: haze_core::player::SharedPlayer, sim: Sim, stop: Arc<std::sync::atomic::AtomicBool>) {
    std::thread::spawn(move || {
        while !stop.load(std::sync::atomic::Ordering::SeqCst) {
            let (pos, loaded) = {
                let mut s = sim.0.lock().unwrap();
                let ready = s.at.elapsed() >= LAG;
                let loaded = ready && !s.loaded;
                if loaded {
                    s.loaded = true;
                }
                (Sim::position(&s), loaded)
            };
            let mut pl = p.blocking_lock();
            if loaded {
                pl.on_event(haze_core::player::EngineEvent::Loaded);
            }
            pl.on_event(haze_core::player::EngineEvent::Position(pos));
            drop(pl);
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

fn sim_player(name: &str) -> (haze_core::player::SharedPlayer, Sim) {
    let session = std::env::temp_dir().join(format!("haze-e2e-sim-{name}-{}.json", std::process::id()));
    let (mut p, _rx) = Player::new(Quiet, 70.0, false, "all".into(), session);
    let sim = Sim::new();
    p.attach(sim.clone());
    (Arc::new(tokio::sync::Mutex::new(p)), sim)
}

/// Saltar para corregir hace un corte: tiene que pasar una vez y no cada pocos segundos.
#[test]
#[ignore]
fn a_slow_engine_is_not_corrected_over_and_over() {
    let server = std::env::var("HAZE_TOGETHER_TEST").expect("HAZE_TOGETHER_TEST");
    let yt = |v: &str| Song {
        id: id_for(v),
        path: format!("https://www.youtube.com/watch?v={v}"),
        title: v.into(),
        artist: "x".into(),
        album: String::new(),
        duration_ms: 240_000,
        mtime: 0,
        folder: String::new(),
        kind: SongKind::Stream,
        thumb: None,
        has_cover: false,
        file: 0,
    };
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (pa, a_sim) = sim_player("a");
    let (pb, b_sim) = sim_player("b");
    tick(pa.clone(), a_sim.clone(), stop.clone());
    tick(pb.clone(), b_sim.clone(), stop.clone());
    let sa = Arc::new(Mutex::new(Status::default()));
    let sb = Arc::new(Mutex::new(Status::default()));

    // Solo en la sala.
    let a = together::start(&server, "Solo", pa.clone(), Fake { songs: vec![], status: sa.clone() });
    wait("A entra", || sa.lock().unwrap().state == "on");
    a.add(&yt("solo")).unwrap();
    std::thread::sleep(Duration::from_secs(16));
    let alone = a_sim.count("seek");

    // Con otro.
    let b = together::start(&server, "Otro", pb.clone(), Fake { songs: vec![], status: sb.clone() });
    wait("B carga", || b_sim.count("load") == 1);
    std::thread::sleep(Duration::from_secs(15));
    let gap = |a: &Sim, b: &Sim| {
        let (a, b) = (a.0.lock().unwrap(), b.0.lock().unwrap());
        Sim::position(&a) - Sim::position(&b)
    };
    let joined = gap(&a_sim, &b_sim);
    let seeks = a_sim.count("seek") + b_sim.count("seek");

    // B se atrasa 0.3 s (un tiron de la red): lo alcanza apurando, sin saltar.
    {
        let mut s = b_sim.0.lock().unwrap();
        s.base -= 0.3;
    }
    std::thread::sleep(Duration::from_secs(20));
    let (a_seeks, b_seeks) = (a_sim.count("seek") - alone, b_sim.count("seek"));
    let drift = gap(&a_sim, &b_sim);
    let speeds = b_sim.count("speed");

    // B pausa desde la notificacion (el motor solo): A tambien, en el mismo segundo.
    b_sim.set_paused(true);
    pb.blocking_lock().on_event(haze_core::player::EngineEvent::Paused(true));
    wait("A pausa", || a_sim.count("pause true") > 0);
    std::thread::sleep(Duration::from_millis(500));
    let paused = gap(&a_sim, &b_sim);
    eprintln!("al entrar A-B {joined:.3} s ({seeks} saltos); despues del tiron {drift:.3} s con {speeds} cambios de velocidad; en pausa {paused:.3} s");
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    let debug: serde_json::Value = ureq::get(format!("{}/together/debug", together::servers(&server)[0])).call().unwrap().body_mut().read_json().unwrap();
    eprintln!("solo: {alone} saltos; juntos: A {a_seeks}, B {b_seeks}");
    eprintln!("A: {:?}", a_sim.0.lock().unwrap().log);
    eprintln!("B: {:?}", b_sim.0.lock().unwrap().log);
    eprintln!("debug: {debug}");
    a.stop();
    b.stop();
    assert_eq!(alone, 0, "solo en la sala salto");
    assert!(a_seeks == 0 && b_seeks <= 1, "juntos saltaron A {a_seeks}, B {b_seeks}");
    assert!(joined.abs() < 0.06, "al entrar, A y B separados {joined:.3} s");
    assert!(drift.abs() < 0.06, "despues del tiron, A y B separados {drift:.3} s");
    assert!(speeds <= 4, "{speeds} cambios de velocidad");
    assert!(paused.abs() < 0.06, "en pausa, A y B separados {paused:.3} s");
}
