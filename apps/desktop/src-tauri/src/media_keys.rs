//! Panel de medios de Windows (SMTC): el control que aparece al tocar las teclas de
//! volumen, las teclas multimedia del teclado y lo que leen apps como HASS.Agent.
//!
//! El panel cuelga de una ventana oculta propia (la principal se destruye al cerrarla). No
//! se usa un `MediaPlayer` de WinRT: con solo crearlo Windows le abre una sesion de audio a
//! Haze, y en el mezclador de volumen aparecia un segundo "Haze" que no mueve nada, al
//! lado del de mpv, que es el que suena.

use std::sync::mpsc;

use tokio::sync::watch;

use crate::library::Song;
use crate::player::PlayerState;
use crate::Control;

pub fn start(mut rx: watch::Receiver<PlayerState>, control: impl Fn(Control) + Send + Sync + 'static) {
    let (tx, updates) = mpsc::channel::<PlayerState>();
    std::thread::spawn(move || {
        #[cfg(windows)]
        if let Err(e) = imp::run(updates, control) {
            log::warn!("SMTC no disponible: {e}");
        }
    });
    tauri::async_runtime::spawn(async move {
        loop {
            let s = rx.borrow_and_update().clone();
            if tx.send(s).is_err() {
                return;
            }
            #[cfg(windows)]
            imp::wake();
            if rx.changed().await.is_err() {
                return;
            }
        }
    });
}

pub fn cover_bytes(song: &Song) -> Option<Vec<u8>> {
    if let Some(url) = &song.thumb {
        let mut body = ureq::get(url).call().ok()?.into_body();
        return body.with_config().limit(5 * 1024 * 1024).read_to_vec().ok();
    }
    crate::library::cover(song).map(|(b, _)| b)
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows::core::{w, HSTRING};
    use windows::Foundation::{TimeSpan, TypedEventHandler};
    use windows::Media::*;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::WinRT::{ISystemMediaTransportControlsInterop, RoInitialize, RO_INIT_MULTITHREADED};
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// La ventana oculta del panel; 0 mientras no existe.
    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    /// "Hay un estado nuevo en el canal".
    const WM_STATE: u32 = WM_APP + 1;

    /// Despierta al hilo del panel para que lea el estado nuevo.
    pub fn wake() {
        let hwnd = WINDOW.load(Ordering::Acquire);
        if hwnd != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as _)), WM_STATE, WPARAM(0), LPARAM(0));
            }
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    /// Una ventana que nunca se muestra, solo para colgarle el panel.
    fn hidden_window() -> windows::core::Result<HWND> {
        unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(wndproc), lpszClassName: w!("HazeMediaKeys"), ..Default::default() };
            RegisterClassW(&class);
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("HazeMediaKeys"), w!("Haze"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, None, None)
        }
    }

    fn span(seconds: f64) -> TimeSpan {
        TimeSpan { Duration: (seconds * 10_000_000.0) as i64 }
    }

    pub fn run(updates: mpsc::Receiver<PlayerState>, control: impl Fn(Control) + Send + Sync + 'static) -> windows::core::Result<()> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        let hwnd = hidden_window()?;
        let interop = windows::core::factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let smtc: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd)? };
        smtc.SetIsEnabled(true)?;
        smtc.SetIsPlayEnabled(true)?;
        smtc.SetIsPauseEnabled(true)?;
        smtc.SetIsNextEnabled(true)?;
        smtc.SetIsPreviousEnabled(true)?;
        smtc.SetIsStopEnabled(false)?;

        smtc.ButtonPressed(&TypedEventHandler::new(
            move |_, args: windows::core::Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
                if let Some(args) = args.as_ref() {
                    let c = match args.Button()? {
                        SystemMediaTransportControlsButton::Play => Some(Control::Play),
                        SystemMediaTransportControlsButton::Pause => Some(Control::Pause),
                        SystemMediaTransportControlsButton::Next => Some(Control::Next),
                        SystemMediaTransportControlsButton::Previous => Some(Control::Previous),
                        _ => None,
                    };
                    if let Some(c) = c {
                        control(c);
                    }
                }
                Ok(())
            },
        ))?;

        let updater = smtc.DisplayUpdater()?;
        updater.SetType(MediaPlaybackType::Music)?;
        let mut last_song: Option<u64> = None;

        let mut apply = |state: PlayerState| -> windows::core::Result<()> {
            let status = match (&state.song, state.playing) {
                (None, _) => MediaPlaybackStatus::Closed,
                (Some(_), true) => MediaPlaybackStatus::Playing,
                (Some(_), false) => MediaPlaybackStatus::Paused,
            };
            let _ = smtc.SetPlaybackStatus(status);

            if let Some(song) = &state.song {
                if last_song != Some(song.id) || song.title.is_empty() {
                    last_song = Some(song.id);
                    let music = updater.MusicProperties()?;
                    music.SetTitle(&HSTRING::from(song.title.as_str()))?;
                    music.SetArtist(&HSTRING::from(song.artist.as_str()))?;
                    music.SetAlbumTitle(&HSTRING::from(song.album.as_str()))?;
                    let _ = updater.SetThumbnail(None);
                    if let Some(bytes) = cover_bytes(song) {
                        if let Ok(r) = thumbnail(&bytes) {
                            let _ = updater.SetThumbnail(&r);
                        }
                    }
                    updater.Update()?;
                }
                let tl = SystemMediaTransportControlsTimelineProperties::new()?;
                tl.SetStartTime(span(0.0))?;
                tl.SetEndTime(span(state.duration))?;
                tl.SetMinSeekTime(span(0.0))?;
                tl.SetMaxSeekTime(span(state.duration))?;
                tl.SetPosition(span(state.position))?;
                let _ = smtc.UpdateTimelineProperties(&tl);
            } else if last_song.take().is_some() {
                let _ = updater.ClearAll();
                let _ = updater.SetType(MediaPlaybackType::Music);
                let _ = updater.Update();
            }
            Ok(())
        };

        // La ventana tiene que atender mensajes (si no, traba a quien les mande algo a todas
        // las ventanas), asi que el hilo espera en GetMessage y el estado nuevo llega como
        // WM_STATE. Lo que se mando antes de que existiera la ventana se lee al arrancar.
        WINDOW.store(hwnd.0 as isize, Ordering::Release);
        let mut msg = MSG::default();
        let mut pending = true;
        loop {
            if pending {
                // Solo importa el ultimo: cada estado es la foto completa.
                let mut latest = None;
                loop {
                    match updates.try_recv() {
                        Ok(s) => latest = Some(s),
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                    }
                }
                if let Some(s) = latest {
                    apply(s)?;
                }
            }
            if !unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
                return Ok(());
            }
            pending = msg.message == WM_STATE;
            unsafe { DispatchMessageW(&msg) };
        }
    }

    fn thumbnail(bytes: &[u8]) -> windows::core::Result<RandomAccessStreamReference> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream.GetOutputStreamAt(0)?)?;
        writer.WriteBytes(bytes)?;
        writer.StoreAsync()?.get()?;
        writer.FlushAsync()?.get()?;
        writer.DetachStream()?;
        RandomAccessStreamReference::CreateFromStream(&stream)
    }
}
