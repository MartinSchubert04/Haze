# Haze

[![Coverage](https://img.shields.io/endpoint?url=https://raw.githubusercontent.com/MartinSchubert04/Haze/badges/coverage.json)](https://github.com/MartinSchubert04/Haze/actions/workflows/coverage.yml)

<img width="1919" height="1130" alt="image" src="https://github.com/user-attachments/assets/8663b5e9-3b7b-46bb-8735-a18497115f2c" />

Music player for Windows: lightweight, sits in the tray and keeps playing with the
window closed.

- **Local library:** multiple source folders, search, sorting and an A-Z index.
- **A real queue:** the context (a folder, all songs) and what you queue by hand
  are separate things; queued songs play first and then the context resumes.
- **YouTube:** search and listen without downloading, or paste a link (Ctrl V anywhere, or
  drag it onto the window) and download it as MP3 with title, artist and a square cover.
  Playlists and SoundCloud or Bandcamp links work too. Downloads keep going
  with the window closed: the tray icon shows the progress and, if "cerrar a la
  bandeja" (close to tray) is off, the app quits on its own when they finish.
- **Playlists:** built in Haze (right click → "Agregar a lista", i.e. Add to playlist) and they don't copy files: the
  playlist only says which songs are in it. They are per user and live on the home server, with a
  copy on each device to use them offline.
- **Sync with the home server:** on launch, every 2 hours or with "Sincronizar ahora" (Sync now),
  the PC and the phone download what they're missing, upload what's new and merge the playlists. Only on the home
  network and without ever deleting a file. The server can have two addresses (the home network IP and
  the Tailscale name): both are tried at once and the first one to answer is used. "Dar de baja" (Remove) on a song hides it on every
  device without deleting it; it can be restored in Ajustes (Settings).
- **Listen together:** with another Haze (PC or phone) connected to the home server, the room
  has its own queue. While it's empty each one listens to their own music; whatever someone
  adds to it plays for everyone at the same time, each at their own volume, and anyone can
  pause, seek or skip it. When it runs out, everyone goes back to their own song where they
  left it. It can be turned off at any moment. Nobody downloads the other's music: a song
  this device has plays from disk, one on the server streams as is (no re-encoding), and one
  only the other person has is uploaded by their Haze to a temporary folder on the server
  (not the music folder) and streams while it uploads. The room is on its own port (7791),
  apart from syncing (7790), so someone from outside can be given access to just the room
  through Tailscale without touching the music or the lists. See `crates/haze-core/src/together.rs`.
- **Favorite folders:** they are the download destinations and the sidebar shortcuts.
- **Mini player:** a small pinned window, always on top.
- **Home Assistant over MQTT:** the entities show up on their own (state, song, cover, buttons,
  volume, shuffle, repeat and "reproducir carpeta" (play folder)).
- **Media keys** and the Windows media panel.
- **Themes and palettes:** the same ones as Ethereon (Default, Warp, Poolsuite FM, Haze, Athanor and
  Neovim), each with its palettes. The background can be the theme's, glass, an image or a
  color. The themes are in `packages/ui/src/themes.css` and the palettes in
  `packages/ui/scripts/palettes.py`, which generates `palettes.css` and `palettes.gen.ts`.

## How it's built

It's a monorepo with two apps and a Discord bot:

| Folder | What it is |
|---|---|
| `apps/desktop/` | The Windows app. |
| `apps/mobile/` | The Android app. The plan and what's left are in [docs/mobile.md](docs/mobile.md). |
| `apps/server/` | Runs in Docker on the server: the library for the TV and the Discord bot (`/play` in the voice channel). The compose file is in `docker-images/haze-bot`. |
| `apps/tizen/` | The app for Samsung TVs: the music comes from the server and plays on the TV. See [docs/tizen.md](docs/tizen.md). |
| `crates/haze-core/` | Queue, settings and player, without Tauri or mpv. Shared by both apps. |
| `plugins/haze-player/` | Tauri plugin in Kotlin: Media3/ExoPlayer and MediaStore for Android. |
| `packages/ui/` | Types, formatting, themes, palettes and fonts used by both UIs. |
| `assets/` | Icon source. |

Inside `apps/desktop/`:

| Part | What it does |
|---|---|
| `src-tauri/` (Rust, Tauri 2) | Library, queue, player, YouTube, MQTT, tray. It's the only thing left alive in the background. |
| `mpv` | Audio engine, in a separate process driven through its IPC. Plays any format and streams. |
| `yt-dlp` + `deno` + `ffmpeg` | Searching and downloading from YouTube. |
| `src/` (Svelte 5) | The UI. Closing the window destroys the whole WebView, which is why it's light in the background. |

The external programs don't ship with the installer: they download themselves to
`%LOCALAPPDATA%\app.haze.player\bin` the first time they're needed. yt-dlp
updates itself every three days, because YouTube changes often.

## Development

Requires Rust (with the Visual Studio Build Tools) and Node 24.

Everything runs from the root:

```
npm install
npm run dev            # the desktop app with live reload
npm run check          # types
cargo test
```

For Android, see [apps/mobile/README.md](apps/mobile/README.md).

To regenerate the icons after changing `assets/icon.svg`:

```
cd apps/desktop
npx tauri icon ../../assets/icon.svg
```

That command also generates Android, iOS and Windows Store icons: from
`src-tauri/icons/` only the ones listed in `tauri.conf.json` are kept.

To debug headless (for example, from a service):

- `HAZE_DEVTOOLS_PORT=9333` opens the WebView's DevTools protocol on that port.
- `HAZE_MPV_ARGS="--ao=null"` passes extra arguments to mpv (useful for testing without
  speakers).

## Publishing a version

```
git tag v0.2.0
git push origin v0.2.0
```

The tag builds both apps and each Release ships the Windows installer and the Android
APK (APK signing and its secrets are in [docs/mobile.md](docs/mobile.md#publishing)).
Both update themselves.

Each app has its own workflow (`desktop.yml` and `android.yml`) and each one only runs if the
push touches something that affects it. `Android` leaves a debug APK as an artifact.

## Data

- Settings: `%APPDATA%\app.haze.player\settings.json`. The MQTT password is stored there in
  plain text.
- Library cache and session: `%LOCALAPPDATA%\app.haze.player\`.
- Playlists and removals (this PC's copy): `%LOCALAPPDATA%\app.haze.player\userdata.json`. The
  server's are in `DATA_DIR/users/<usuario>.json` (see `apps/server/src/web.rs`).
