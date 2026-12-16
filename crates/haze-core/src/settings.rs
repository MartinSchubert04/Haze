//! Preferencias del usuario. Se guardan como JSON en la carpeta de datos de la app
//! (`%APPDATA%\app.haze.player\settings.json`).
//!
//! Todos los campos tienen valor por defecto: un archivo viejo, al que le falta algo
//! que se agrego despues, se sigue leyendo sin perder lo demas.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Carpetas de donde sale la biblioteca.
    pub sources: Vec<String>,
    /// Carpetas que se quitaron de la biblioteca (Android: ahi la biblioteca es todo
    /// MediaStore, asi que se oculta lo que no se quiere ver).
    pub hidden_folders: Vec<String>,
    /// Carpetas favoritas para guardar lo que se baja de YouTube.
    pub download_folders: Vec<String>,
    /// La que se propone primero al bajar.
    pub default_download_folder: Option<String>,
    pub appearance: Appearance,
    pub playback: Playback,
    pub behavior: Behavior,
    pub ha: HomeAssistant,
    pub discord: Discord,
    pub sync: Sync,
    pub together: Together,
    pub shortcuts: Shortcuts,
    pub song_sort: String,
    pub folder_sort: String,
    /// Orden de la pantalla Listas.
    pub list_sort: String,
    /// Orden de las canciones adentro de una lista: "custom" es el de la lista.
    pub list_song_sort: String,
    /// Salida de audio (escritorio): el id que le da mpv ("wasapi/{...}"). Vacio: la que
    /// tenga Windows por defecto.
    pub audio_device: String,
    /// El nombre de esa salida, para mostrarla en Ajustes aunque no este conectada.
    pub audio_device_name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Appearance {
    /// Tema de la interfaz: "default", "warp", "poolsuite", "haze", "athanor" o "neovim"
    /// (ver `packages/ui/src/themes.css`).
    pub theme: String,
    /// Paleta del tema. Vacia: la primera del tema.
    pub palette: String,
    /// Ya no se elige: el acento sale de la paleta. Queda para leer ajustes viejos.
    pub accent: String,
    /// "theme" (el fondo del tema), "glass" (escritorio desenfocado), "image" o "color".
    /// "haze" (la bruma, de antes de los temas) se toma como "theme".
    pub background: String,
    pub background_color: String,
    pub background_image: Option<String>,
    /// 0..1: cuanto se oscurece el fondo para que el texto se lea.
    pub dim: f32,
    /// Desenfoque extra de la imagen de fondo, en px.
    pub blur: f32,
    /// Teñir la pantalla de reproduccion con el color de la caratula.
    pub tint_from_artwork: bool,
    /// Color de las carpetas. Vacio: el acento de la paleta.
    pub folder_color: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Playback {
    pub volume: f64,
    pub shuffle: bool,
    /// "off", "all" o "one".
    pub repeat: String,
    /// Retomar la ultima cancion al abrir.
    pub resume: bool,
    /// Ganancia extra en dB (Android, de 0 a 12) para auriculares que suenan bajos aun
    /// con el volumen del telefono al maximo.
    pub boost: f64,
    pub last_song: Option<String>,
    pub last_context: Option<String>,
    pub last_position: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Behavior {
    /// Cerrar la ventana la manda a la bandeja en vez de salir.
    pub close_to_tray: bool,
    pub start_hidden: bool,
    pub mini_on_top: bool,
    pub mini_position: Option<(i32, i32)>,
    /// Donde quedo la ventana grande al cerrarse.
    pub main_window: Option<WindowBounds>,
}

/// Posicion y tamaño de una ventana, en pixeles fisicos y por afuera (con el borde
/// invisible de la sombra). Si estaba maximizada, la posicion y el tamaño son los de antes
/// de maximizar: a eso vuelve al restaurarla.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WindowBounds {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

/// Atajos globales, como acelerador de Tauri ("Ctrl+Alt+Shift+Space"). Vacio = sin atajo.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Shortcuts {
    pub toggle: String,
    pub next: String,
    pub previous: String,
    pub volume_up: String,
    pub volume_down: String,
    pub mini: String,
    /// Un tema al azar de toda la biblioteca.
    pub random: String,
}

impl Shortcuts {
    pub fn list(&self) -> [(&'static str, &str); 7] {
        [
            ("toggle", &self.toggle),
            ("next", &self.next),
            ("previous", &self.previous),
            ("volumeUp", &self.volume_up),
            ("volumeDown", &self.volume_down),
            ("mini", &self.mini),
            ("random", &self.random),
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HomeAssistant {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    /// Nombre del dispositivo en HA. De ahi salen los entity_id.
    pub device_name: String,
}

/// Bot de Discord (solo escritorio): entra al canal de voz donde este el dueño del bot y
/// pone lo mismo que suena en Haze.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Discord {
    pub enabled: bool,
    pub token: String,
    /// Mientras el bot esta en un canal, la PC no suena: se escucha por Discord.
    pub mute_local: bool,
}

impl Default for Discord {
    fn default() -> Self {
        Self { enabled: false, token: String::new(), mute_local: true }
    }
}

/// Sincronizar con el server de casa (ver `haze_core::sync`): la musica de `folder` con la
/// del server, y las listas y bajas de `user`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Sync {
    pub enabled: bool,
    /// IP o URL del server ("192.168.0.100"; el puerto es 7790). Puede traer varias
    /// separadas por comas (la de casa y la de Tailscale): ver `sync::servers`.
    pub server: String,
    /// De quien son las listas.
    pub user: String,
    /// La carpeta que se sincroniza (escritorio). En Android es siempre `Music/Haze`.
    pub folder: String,
    /// Cada cuantos minutos se sincroniza solo (Android).
    pub interval: u32,
}

impl Sync {
    /// Cada cuanto toca la vuelta automatica: entre 1 minuto y una semana.
    pub fn every(&self) -> std::time::Duration {
        std::time::Duration::from_secs(u64::from(self.interval.clamp(1, 7 * 24 * 60)) * 60)
    }
}

impl Default for Sync {
    fn default() -> Self {
        // En la PC viene prendido; en el telefono se prende en Ajustes.
        Self {
            enabled: cfg!(not(target_os = "android")),
            server: String::new(),
            user: "default".into(),
            folder: String::new(),
            interval: 5,
        }
    }
}

/// Escuchar juntos (ver `haze_core::together`): con quien se escucha lo arma el server de
/// casa; prenderlo o apagarlo no se guarda (al abrir Haze, cada uno escucha lo suyo).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Together {
    /// Donde esta la sala: IP, nombre o URL (el puerto es 7791). Vacio: el server de
    /// sincronizar y `mrtn-server` por Tailscale (`together::server_for`). Puede traer
    /// varias separadas por comas, como `sync.server`.
    pub server: String,
    /// Como lo ven los demas. Vacio: el usuario de sincronizar o el nombre del aparato.
    pub name: String,
}

impl Default for Settings {
    fn default() -> Self {
        let music = dirs_music();
        Self {
            sources: music.iter().cloned().collect(),
            hidden_folders: Vec::new(),
            download_folders: music.iter().cloned().collect(),
            default_download_folder: music,
            appearance: Appearance::default(),
            playback: Playback::default(),
            behavior: Behavior::default(),
            ha: HomeAssistant::default(),
            discord: Discord::default(),
            sync: Sync::default(),
            together: Together::default(),
            shortcuts: Shortcuts::default(),
            song_sort: "title_asc".into(),
            folder_sort: "name_asc".into(),
            list_sort: "name_asc".into(),
            list_song_sort: "custom".into(),
            audio_device: String::new(),
            audio_device_name: String::new(),
        }
    }
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: "haze".into(),
            palette: String::new(),
            accent: "#f9e2af".into(),
            background: "theme".into(),
            background_color: "#0f1720".into(),
            background_image: None,
            dim: 0.45,
            blur: 0.0,
            tint_from_artwork: true,
            folder_color: String::new(),
        }
    }
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            volume: 70.0,
            shuffle: false,
            repeat: "all".into(),
            resume: true,
            boost: 0.0,
            last_song: None,
            last_context: None,
            last_position: 0.0,
        }
    }
}

impl Default for Behavior {
    fn default() -> Self {
        Self { close_to_tray: true, start_hidden: false, mini_on_top: true, mini_position: None, main_window: None }
    }
}

// Todos con Ctrl+Alt+Shift: Ctrl+Alt solo es AltGr en teclados en espanol (robaria
// caracteres como la @) y Ctrl+Alt+flechas rota la pantalla con algunos drivers de Intel.
impl Default for Shortcuts {
    fn default() -> Self {
        let k = |key: &str| format!("Ctrl+Alt+Shift+{key}");
        Self {
            toggle: k("Space"),
            next: k("ArrowRight"),
            previous: k("ArrowLeft"),
            volume_up: k("ArrowUp"),
            volume_down: k("ArrowDown"),
            mini: k("KeyM"),
            random: k("KeyR"),
        }
    }
}

impl Default for HomeAssistant {
    fn default() -> Self {
        Self {
            enabled: false,
            host: String::new(),
            port: 1883,
            username: String::new(),
            password: String::new(),
            device_name: default_device_name(),
        }
    }
}

/// Con el nombre de la PC o el modelo del telefono: dos aparatos con Haze no se pisan
/// en HA.
#[cfg(not(target_os = "android"))]
fn default_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .map(|n| format!("Haze {}", n.to_uppercase()))
        .unwrap_or_else(|_| "Haze PC".into())
}

#[cfg(target_os = "android")]
fn default_device_name() -> String {
    std::process::Command::new("getprop")
        .arg("ro.product.model")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|m| !m.is_empty())
        .map(|m| format!("Haze {m}"))
        .unwrap_or_else(|| "Haze Android".into())
}

fn dirs_music() -> Option<String> {
    std::env::var("USERPROFILE")
        .ok()
        .map(|home| PathBuf::from(home).join("Music"))
        .filter(|p| p.is_dir())
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}

impl Settings {
    pub fn load(path: &PathBuf) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Escribe a un temporal y renombra: si se corta la luz a mitad, no queda un JSON roto.
    pub fn save(&self, path: &PathBuf) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = path.with_extension("json.tmp");
        if let Ok(json) = serde_json::to_string_pretty(self) {
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }
}
