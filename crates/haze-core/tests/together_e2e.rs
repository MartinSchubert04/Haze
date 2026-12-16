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

    let (pa, la) = player("a");
    let (pb, lb) = player("b");
    pa.blocking_lock().play_context(vec![Arc::new(a_song.clone()), Arc::new(yt.clone())], 0, "A".into());

    let sa = Arc::new(Mutex::new(Status::default()));
    let sb = Arc::new(Mutex::new(Status::default()));
    let a = together::start(&server, "Martin", pa.clone(), Fake { songs: vec![a_song.clone()], status: sa.clone() });
    wait("A entra", || sa.lock().unwrap().state == "on");
    let b = together::start(&server, "Machu", pb.clone(), Fake { songs: vec![], status: sb.clone() });

    // B escucha el tema de A desde el server; A lo sube.
    let url = format!("{base}/together/audio/{}", a_song.file_key());
    wait("B carga el tema de A", || lb.has(|l| l.starts_with(&format!("load {url} "))));
    wait("A ve a B", || sa.lock().unwrap().members == ["Machu"]);
    wait("B ve a A", || sb.lock().unwrap().members == ["Martin"]);

    let agent = ureq::agent();
    let mut got = Vec::new();
    agent.get(&url).call().unwrap().into_body().into_reader().read_to_end(&mut got).unwrap();
    assert!(got == bytes, "el audio llega tal cual ({} de {} bytes)", got.len(), bytes.len());
    let mut part = Vec::new();
    let resp = agent.get(&url).header("Range", "bytes=1000-1999").call().unwrap();
    assert_eq!(resp.status(), 206);
    resp.into_body().into_reader().read_to_end(&mut part).unwrap();
    assert!(part == bytes[1000..2000]);

    // Lo que hace B le pasa a A.
    pb.blocking_lock().set_paused(true);
    wait("A pausa", || la.has(|l| l == "pause true"));
    pb.blocking_lock().seek(50.0);
    wait("A adelanta", || la.has(|l| l == "seek 50"));
    pb.blocking_lock().set_paused(false);
    wait("A sigue", || la.has(|l| l == "pause false"));

    // "Siguiente" en B lo resuelve la cola de A, y B lo sigue.
    pb.blocking_lock().next();
    wait("A pasa al siguiente", || la.has(|l| l.starts_with("load https://www.youtube.com/watch?v=e2e")));
    wait("B tambien", || lb.has(|l| l.starts_with("load https://www.youtube.com/watch?v=e2e")));

    // A se va: B queda solo.
    a.stop();
    wait("B ve que A se fue", || sb.lock().unwrap().members.is_empty());
    b.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
