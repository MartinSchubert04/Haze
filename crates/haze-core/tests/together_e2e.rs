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
    fn open(&self, song: &Song) -> Option<(Box<dyn Read + Send>, u64)> {
        let f = std::fs::File::open(&song.path).ok()?;
        let n = f.metadata().ok()?.len();
        Some((Box::new(f), n))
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
