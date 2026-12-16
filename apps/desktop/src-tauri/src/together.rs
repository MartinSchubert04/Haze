//! Escuchar juntos (ver `haze_core::together`): prender o apagar la sala desde la
//! interfaz. Prendido no se guarda: al abrir Haze cada uno escucha lo suyo.

use std::io::Read;
use std::sync::Mutex;

use haze_core::song::Song;
use haze_core::together::{self, Host, Session, Status};
use tauri::{AppHandle, Emitter, Manager};

use crate::AppState;

#[derive(Default)]
pub struct Together {
    session: Mutex<Option<Session>>,
    status: Mutex<Status>,
}

impl Together {
    pub fn status(&self) -> Status {
        let s = self.status.lock().unwrap().clone();
        if s.state.is_empty() {
            Status { state: "off".into(), ..s }
        } else {
            s
        }
    }
}

struct Desktop(AppHandle);

impl Host for Desktop {
    fn local(&self, key: u64) -> Option<Song> {
        let state = self.0.state::<AppState>();
        let lib = state.library.read().unwrap();
        lib.songs.iter().find(|s| s.file_key() == key).map(|s| (**s).clone())
    }

    fn open(&self, song: &Song) -> Option<(Box<dyn Read + Send>, u64, String)> {
        let f = std::fs::File::open(&song.path).ok()?;
        let size = f.metadata().ok()?.len();
        let ext = std::path::Path::new(&song.path).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        Some((Box::new(f), size, ext))
    }

    fn version(&self) -> String {
        format!("pc {}", self.0.package_info().version)
    }

    fn status(&self, status: &Status) {
        *self.0.state::<AppState>().together.status.lock().unwrap() = status.clone();
        let _ = self.0.emit("together://status", status);
    }
}

/// Con quien y como: la sala de Ajustes o, si no hay, el server de sincronizar y
/// `mrtn-server` por Tailscale; el nombre
/// de Ajustes, el usuario de sincronizar o el de la PC.
fn config(app: &AppHandle) -> (String, String) {
    let settings = app.state::<AppState>().settings.lock().unwrap().clone();
    let server = together::server_for(&settings.together.server, &settings.sync.server);
    let name = [settings.together.name, settings.sync.user]
        .into_iter()
        .map(|n| n.trim().to_string())
        .find(|n| !n.is_empty() && n != "default")
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_else(|| "PC".into());
    (server, name)
}

/// Corre `f` con la sala, fuera del hilo de async (espera a la sala).
async fn with_session(app: &AppHandle, f: impl FnOnce(&Session) -> Result<(), String> + Send + 'static) -> Result<(), String> {
    let h = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = h.state::<AppState>();
        let guard = state.together.session.lock().unwrap();
        let session = guard.as_ref().ok_or("Primero prendé escuchar juntos")?;
        f(session)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Agrega un tema a la cola de la sala: suena para todos.
#[tauri::command]
pub async fn together_add(app: AppHandle, song: Song) -> Result<(), String> {
    with_session(&app, move |s| s.add(&song)).await
}

/// Saca un tema de la cola de la sala (o corta el que suena, para todos).
#[tauri::command]
pub async fn together_remove(app: AppHandle, id: u64) -> Result<(), String> {
    with_session(&app, move |s| s.remove(id)).await
}

#[tauri::command]
pub async fn together_set(app: AppHandle, on: bool) -> Result<Status, String> {
    let (server, name) = config(&app);
    // Arrancar y parar toman el reproductor sin esperar: fuera del hilo de async.
    let h = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = h.state::<AppState>();
        let old = state.together.session.lock().unwrap().take();
        if let Some(old) = old {
            old.stop_now();
        }
        if on {
            let player = state.player.clone();
            let session = together::start(&server, &name, player, Desktop(h.clone()));
            *state.together.session.lock().unwrap() = Some(session);
        } else {
            let off = Status { state: "off".into(), ..Default::default() };
            *state.together.status.lock().unwrap() = off.clone();
            let _ = h.emit("together://status", &off);
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(app.state::<AppState>().together.status())
}

/// Al cerrar Haze: avisa que se va, asi los demas no lo esperan.
pub fn shutdown(app: &AppHandle) {
    if let Some(s) = app.state::<AppState>().together.session.lock().unwrap().take() {
        s.stop();
    }
}

pub fn status(app: &AppHandle) -> Status {
    app.state::<AppState>().together.status()
}
