# Haze

[![Coverage](https://img.shields.io/endpoint?url=https://raw.githubusercontent.com/MartinSchubert04/Haze/badges/coverage.json)](https://github.com/MartinSchubert04/Haze/actions/workflows/coverage.yml)

<img width="1919" height="1130" alt="image" src="https://github.com/user-attachments/assets/8663b5e9-3b7b-46bb-8735-a18497115f2c" />

Reproductor de música para Windows: liviano, queda en la bandeja y sigue sonando con la
ventana cerrada.

- **Biblioteca local:** varias carpetas fuente, búsqueda, orden y un índice A-Z.
- **Cola de verdad:** el contexto (carpeta, todas las canciones) y lo que encolás a mano
  son cosas distintas; lo encolado suena antes y después se retoma el contexto.
- **YouTube:** buscar y escuchar sin bajar, o pegar un link (Ctrl V en cualquier lado, o
  arrastrarlo a la ventana) y bajarlo como MP3 con título, artista y tapa cuadrada.
  Sirven también las playlists y los links de SoundCloud o Bandcamp. Las descargas siguen
  con la ventana cerrada: el ícono de la bandeja muestra el avance y, si "cerrar a la
  bandeja" está apagado, la app sale sola cuando terminan.
- **Listas:** se arman en Haze (clic derecho → Agregar a lista) y no copian archivos: la
  lista solo dice qué canciones son. Son por usuario y viven en el server de casa, con una
  copia en cada aparato para usarlas sin conexión.
- **Sincronizar con el server de casa:** al abrir, cada 2 horas o con "Sincronizar ahora",
  la PC y el celu bajan lo que les falta, suben lo nuevo y juntan las listas. Solo en la red
  de casa y sin borrar nunca un archivo. "Dar de baja" una canción la oculta en todos los
  aparatos sin borrarla; se restaura en Ajustes.
- **Carpetas favoritas:** son los destinos de descarga y los accesos de la barra lateral.
- **Mini reproductor:** una ventanita fija, siempre arriba.
- **Home Assistant por MQTT:** las entidades aparecen solas (estado, canción, tapa, botones,
  volumen, aleatorio, repetir y "reproducir carpeta").
- **Teclas multimedia** y el panel de medios de Windows.
- **Temas y paletas:** los mismos de Ethereon (Default, Warp, Poolsuite FM, Haze, Athanor y
  Neovim), cada uno con sus paletas. El fondo puede ser el del tema, vidrio, una imagen o un
  color. Los temas están en `packages/ui/src/themes.css` y las paletas en
  `packages/ui/scripts/palettes.py`, que genera `palettes.css` y `palettes.gen.ts`.

## Cómo está hecho

Es un monorepo con dos apps y un bot de Discord:

| Carpeta | Qué es |
|---|---|
| `apps/desktop/` | La app de Windows. |
| `apps/mobile/` | La app de Android. El plan y lo que falta están en [docs/mobile.md](docs/mobile.md). |
| `apps/server/` | Corre en Docker en el server: la biblioteca para la tele y el bot de Discord (`/play` en el canal de voz). El compose está en `docker-images/haze-bot`. |
| `apps/tizen/` | La app de las teles Samsung: la música sale del server y suena en la tele. Ver [docs/tizen.md](docs/tizen.md). |
| `crates/haze-core/` | Cola, ajustes y reproductor, sin Tauri ni mpv. Lo comparten las dos apps. |
| `plugins/haze-player/` | Plugin de Tauri en Kotlin: Media3/ExoPlayer y MediaStore para Android. |
| `packages/ui/` | Tipos, formato, temas, paletas y fuentes que usan las dos interfaces. |
| `assets/` | Fuente del ícono. |

Dentro de `apps/desktop/`:

| Parte | Qué hace |
|---|---|
| `src-tauri/` (Rust, Tauri 2) | Biblioteca, cola, reproductor, YouTube, MQTT, bandeja. Es lo único que queda vivo de fondo. |
| `mpv` | Motor de audio, en un proceso aparte manejado por su IPC. Reproduce cualquier formato y streams. |
| `yt-dlp` + `deno` + `ffmpeg` | Buscar y bajar de YouTube. |
| `src/` (Svelte 5) | La interfaz. Al cerrar la ventana se destruye el WebView entero, por eso de fondo pesa poco. |

Los programas externos no vienen en el instalador: se bajan solos a
`%LOCALAPPDATA%\app.haze.player\bin` la primera vez que hacen falta. yt-dlp se
actualiza solo cada tres días, porque YouTube cambia seguido.

## Desarrollo

Requiere Rust (con las Build Tools de Visual Studio) y Node 24.

Todo se corre desde la raíz:

```
npm install
npm run dev            # la app de escritorio con recarga en vivo
npm run check          # tipos
cargo test
```

Para Android, ver [apps/mobile/README.md](apps/mobile/README.md).

Para regenerar los íconos después de cambiar `assets/icon.svg`:

```
cd apps/desktop
npx tauri icon ../../assets/icon.svg
```

Ese comando también genera íconos de Android, iOS y la Store de Windows: de
`src-tauri/icons/` se conservan solo los que lista `tauri.conf.json`.

Para depurar sin pantalla (por ejemplo, desde un servicio):

- `HAZE_DEVTOOLS_PORT=9333` abre el protocolo de DevTools del WebView en ese puerto.
- `HAZE_MPV_ARGS="--ao=null"` le pasa argumentos extra a mpv (sirve para probar sin
  parlantes).

## Publicar una versión

```
git tag v0.2.0
git push origin v0.2.0
```

El tag compila las dos apps y cada Release trae el instalador de Windows y el APK de
Android (la firma del APK y sus secrets están en [docs/mobile.md](docs/mobile.md#publicar)).
Las dos se actualizan solas.

Cada app tiene su workflow (`desktop.yml` y `android.yml`) y cada uno corre solo si el
push toca algo que le afecta. `Android` deja un APK de debug como artefacto.

## Datos

- Ajustes: `%APPDATA%\app.haze.player\settings.json`. La clave de MQTT queda ahí en
  texto plano.
- Cache de la biblioteca y sesión: `%LOCALAPPDATA%\app.haze.player\`.
- Listas y bajas (la copia de esta PC): `%LOCALAPPDATA%\app.haze.player\userdata.json`. Las del
  server están en `DATA_DIR/users/<usuario>.json` (ver `apps/server/src/web.rs`).
