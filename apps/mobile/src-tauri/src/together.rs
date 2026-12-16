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

struct Phone(AppHandle);

impl Host for Phone {
    fn local(&self, key: u64) -> Option<Song> {
        let state = self.0.state::<AppState>();
        let lib = state.library.read().unwrap();
        lib.songs.iter().find(|s| s.file_key() == key).map(|s| (**s).clone())
    }

    fn open(&self, song: &Song) -> Option<(Box<dyn Read + Send>, u64, String)> {
        // `song.path` es un content://: se abre el archivo por su ruta (con el permiso de
        // leer musica alcanza).
        let path = self.0.state::<AppState>().library.read().unwrap().file_path(song.id)?;
        let ext = std::path::Path::new(&path).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let f = std::fs::File::open(path).ok()?;
        let size = f.metadata().ok()?.len();
        Some((Box::new(f), size, ext))
    }

    fn version(&self) -> String {
        format!("android {}", self.0.package_info().version)
    }

    fn status(&self, status: &Status) {
        *self.0.state::<AppState>().together.status.lock().unwrap() = status.clone();
        let _ = self.0.emit("together://status", status);
    }
}

/// Con quien y como: la sala de Ajustes o, si no hay, el server de sincronizar y
/// `mrtn-server` por Tailscale; el nombre
/// de Ajustes, el usuario de sincronizar o el modelo del telefono.
fn config(app: &AppHandle) -> (String, String) {
    let settings = app.state::<AppState>().settings.lock().unwrap().clone();
    let server = together::server_for(&settings.together.server, &settings.sync.server);
    let name = [settings.together.name, settings.sync.user]
        .into_iter()
        .map(|n| n.trim().to_string())
        .find(|n| !n.is_empty() && n != "default")
        .unwrap_or_else(|| settings.ha.device_name.trim_start_matches("Haze ").to_string());
    (server, name)
}

/// Corre `f` con la sala, fuera del hilo de async (espera a la sala).
async fn with_session(app: &AppHandle, f: impl FnOnce(&Session) -> Result<(), String> + Send + 'static) -> Result<(), String> {
    let h = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let state = h.state::<AppState>();
        let guard = state.together.session.lock().unwrap();
        let session = guard.as_ref().ok_or("Turn on listen together first")?;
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
            let session = together::start(&server, &name, player, Phone(h.clone()));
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

pub fn status(app: &AppHandle) -> Status {
    app.state::<AppState>().together.status()
}
