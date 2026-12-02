# Discord bot

Desktop Haze can run a bot that joins the voice channel you're in and plays the
same thing that's playing in Haze. Others in the channel add songs to the same queue with `/play`.

When off it uses nothing: no connection, no tasks. On and not in a channel, it's a single
connection to Discord. Audio is only set up with the bot inside a channel.

## Creating the bot (once)

1. Go to <https://discord.com/developers/applications> → **New Application** → give it
   a name (for example "Haze").
2. **Bot** → **Reset Token** → copy the token. You don't need to turn on any "Privileged
   Gateway Intent".
3. In Haze: **Ajustes → Discord** (Settings → Discord) → paste the token → **Guardar** (Save) → turn on **Prender el bot** (Turn on the bot).
4. When it says "Conectado" (Connected), tap **Sumar a un servidor** (Add to a server) and pick the server.

The bot follows the application's owner (the account that created it): when you join a
voice channel on that server, it joins; when you leave, it leaves.

## Commands

They only work for whoever is in the same voice channel as the bot.

| Command | What it does |
| --- | --- |
| `/play <búsqueda o link>` | Searches YouTube (or opens the link, playlists too) and adds it to the queue |
| `/subir <archivo>` | Adds your own audio file |
| `/saltar` | Skips to the next song |
| `/pausa` | Pauses or resumes |
| `/cola` | What's coming up |
| `/sonando` | What's playing |

## How it works

- The PC's engine (mpv) stays in charge: the time, the end of each song and the queue come
  from there. The bot repeats every command (load, pause, seek, volume) in the channel.
- With **Silenciar la PC** (Mute the PC) on, while the bot is in a channel the PC's speakers
  stay at 0 and you hear it through Discord, with no echo.
- Local files: it reads them directly. YouTube and other sites: yt-dlp resolves the audio
  (the same yt-dlp and deno as the app). Discord attachments: over HTTP.
- Bots can't join direct message calls or group calls: only servers.
- A bot is in only one channel per server; since it follows a single person, there are no clashes.

## Building

Opus (the voice codec) is built from the source bundled with `libopus_sys` and needs
CMake. `.cargo/config.toml` fixes where it gets installed on Windows (see
`.cargo/opus-install.cmake`).
