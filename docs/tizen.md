# Haze for Samsung (Tizen)

The app for Samsung TVs (`apps/tizen`). Unlike Mythos, the app is entirely local
(`index.html`, `app.js`, `app.css`, no build): the TV can't read the music on the PC, so
the library lives on the server and is served by `apps/server` (the same container as the
Discord bot). The audio plays on the TV.

## Where everything goes

```
apps/tizen/
  config.xml     id HazeMusic1.Haze (the package has to be 10 characters), privileges
  index.html     the screens: choose server, the app and "Sonando" (the turntable)
  app.js         everything: remote control, lists, queue, player, lyrics
  app.css        Haze theme + the color of the playing cover (--tint)
  fonts/         Inter (the same as desktop)
  build.ps1      builds a signed build\Haze.wgt and, with -Tv <ip>, installs and opens it
apps/server/src/web.rs   the library over HTTP (below)
```

## The server

`apps/server` serves the music in `MUSIC_DIR` (in the container, `/music`) on port 7790:

| Route | What it returns |
|---|---|
| `GET /api/health` | `{ ok, app: "haze", songs }`: the TV uses it to find the server |
| `GET /api/library` | all songs, with the folder relative to the music root |
| `GET /api/cover/{id}?s=600` | the cover scaled down to that side length (cached in `DATA_DIR/covers`) |
| `GET /api/audio/{id}` | the file, with Range |
| `GET /api/lyrics/{id}` | the `.lrc` sitting next to the song |
| `GET /api/yt/search?q=` | search YouTube |
| `GET /api/yt/audio?url=` | listen from YouTube (the server proxies the audio, see below) |
| `POST /api/yt/save` | download as MP3 to `MUSIC_DIR/YouTube` |
| `GET /api/yt/saves` | download progress |
| `GET /api/user/{user}` | that user's playlists and removals (the TV only reads them) |
| `POST /api/rescan` | re-read the folder (happens on its own every 15 min) |

No login: it's meant for the home network and the port isn't opened on the router. The Discord bot becomes
optional (without `DISCORD_TOKEN` only this is left). The example compose file is in
`apps/server/docker-compose.example.yml`; the real one, in `docker-images/haze-bot` on the server.

**The music** goes in folders like the PC's. Genre folders can be hardlinks from `All`:
the TV shows one entry per file in "Canciones" (Songs) (like desktop) and each folder with its
own. To copy it from the PC keeping the hardlinks, a `.tar` (Python's `tarfile`
preserves them) and `tar -x -C ~/music` on the server.

**YouTube.** `yt-dlp` gives the direct audio URL (m4a, HTTPS formats only; HLS ones can't
be passed through). Two YouTube quirks the server works around:

- It rejects the `Range` header (and requests without a range) with 403: you have to request in chunks with
  `&range=a-b` in the URL. The server translates the TV's `Range` into 10 MB chunks.
- A freshly requested URL returns 403 for the first ~3 s and then works: the same one is retried after a
  pause (requesting another doesn't help, it's new too).

## The app

- **Inicio** (Home): shuffle all, continue listening, recently added, the playlists and the folders
  (cover mosaic). **Canciones** (Songs): all of them, A to Z. **Buscar** (Search): in the library, as you
  type, and "Buscar en YouTube" (Search YouTube). **YouTube**: search, listen and **Guardar** (Save) to the server.
- **Playlists and removals**: they're per-user Haze data, not folders. The TV requests them along with the
  library (and when returning to the app) from `/api/user/<usuario>`: each playlist is a list of file keys
  (`file` in `/api/library`) in order, one per file; the ones the server doesn't have don't
  show up. Removed ones (`removed`) aren't shown anywhere (songs, folders,
  playlists, search, recently added, shuffle), even if the file is still there. If the server is old and doesn't
  respond, no playlists or removals. The TV doesn't edit them: they're built on the other devices.
- **User**: `haze.tv.user` (empty means `default`), changed in "Choose server" or with
  `?user=` (like `?server=`, without saving it).
- **Long lists** (`VList`): only draw the visible rows; holding a key accelerates
  (by 1, 3 and 8) and CH+/CH- move one screen at a time. To the right of each row, "A la cola" (Add to queue) (or
  "Guardar" in YouTube).
- **The queue** like on desktop: the context plus what's queued by hand, which plays first.
  Shuffle and repeat (all / this song). It's saved on the TV and on return "Seguir
  escuchando" (Continue listening) shows up.
- **Sonando** (Now Playing): opens when a song is played. The sleeve with the cover and the record peeking out, with the cover
  as its label. The record spins at 33⅓ (Web Animations) and speeds up and slows down on play and pause;
  the vinyl's sheen stays still (like real light). The tonearm moves onto the record and advances
  with the song. On song change the arm lifts, the record goes back into the sleeve, the cover changes
  and the new one comes out. The background is the blurred cover and the accent color comes from the cover.
  With lyrics (`.lrc`), the current line stays in the middle; without timestamps, it scrolls evenly with the song.
  After 9 s without touching the remote, the controls hide and only the picture remains.
- **Keys**: play/pause, fast-forward and rewind (held, the jump grows), next and
  previous (and CH+/CH- in "Sonando"); registered with `tizen.tvinputdevice`. Back: closes
  "Sonando", leaves the folder, returns to the sidebar, to the home screen and only then exits.
- **Screensaver** off while playing (`webapis.appcommon`).
- **Choose server**: type the IP (and the user) (without `http://` or a port it uses `:7790`) or **Buscar en esta
  red** (Search this network), which tries `/api/health` on the 254 addresses of the TV's network.

## Performance

The UN50DU7000 rasterizes on the CPU (see Mythos's `docs/tizen.md`): no `backdrop-filter`, the
blurred background is drawn once per song, whatever is always moving (record, glow,
equalizer) is `transform`/`opacity` on its own layer, focus isn't animated and lists and
rows scroll in one jump. While "Sonando" is open, the app underneath isn't drawn.

## Building, signing and installing

It uses the same tools and certificates as Mythos (Tizen Studio CLI and the
`Mythos` signing profile, see Mythos's `docs/tizen.md`): the distributor certificate names the TV, not
the app.

```
cd apps/tizen
.\build.ps1                       # signed build\Haze.wgt
.\build.ps1 -Tv 192.168.0.139     # also: sdb connect, install and open
```

To test on the PC: the server with `MUSIC_DIR`, `DATA_DIR` and `HAZE_WEB_BIND=127.0.0.1`
(`cargo run -p haze-bot`), and `apps/tizen/index.html?server=127.0.0.1` in Chrome (arrows,
Enter, Esc = back, space = play/pause).
