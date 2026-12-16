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

    fn open(&self, song: &Song) -> Option<(Box<dyn Read + Send>, u64)> {
        // `song.path` es un content://: se abre el archivo por su ruta (con el permiso de
        // leer musica alcanza).
        let path = self.0.state::<AppState>().library.read().unwrap().file_path(song.id)?;
        let f = std::fs::File::open(path).ok()?;
        let size = f.metadata().ok()?.len();
        Some((Box::new(f), size))
    }

    fn status(&self, status: &Status) {
        *self.0.state::<AppState>().together.status.lock().unwrap() = status.clone();
        let _ = self.0.emit("together://status", status);
    }
}

/// Con quien y como: la sala de Ajustes o, si no hay, el server de sincronizar; el nombre
/// de Ajustes, el usuario de sincronizar o el modelo del telefono.
fn config(app: &AppHandle) -> (String, String) {
    let settings = app.state::<AppState>().settings.lock().unwrap().clone();
    let server = if settings.together.server.trim().is_empty() { settings.sync.server } else { settings.together.server };
    let name = [settings.together.name, settings.sync.user]
        .into_iter()
        .map(|n| n.trim().to_string())
        .find(|n| !n.is_empty() && n != "default")
        .unwrap_or_else(|| settings.ha.device_name.trim_start_matches("Haze ").to_string());
    (server, name)
}

#[tauri::command]
pub async fn together_set(app: AppHandle, on: bool) -> Result<Status, String> {
    let (server, name) = config(&app);
    if on && together::servers(&server).is_empty() {
        return Err("Set the server first (Settings → Listen together)".into());
    }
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
