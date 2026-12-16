// Tipos y llamadas al backend de Rust.
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import type { DownloadJob, LinkInfo, List, PlayerState, QueueEntry, QueueView, Settings, Song, SyncReport, TogetherItem, TogetherStatus, UserData, UserOp } from "@haze/ui/types";

export type { DownloadJob, LinkInfo, List, PlayerState, QueueEntry, QueueView, Settings, Song, SyncReport, TogetherItem, TogetherStatus, UserData, UserOp };

/** Una salida de audio de Windows (`mpv::AudioDevice`). */
export type AudioDevice = { id: string; name: string };

export type UpdateInfo ={ version: string; status: "downloading" | "ready" };

/** El bot de Discord. */
export type DiscordStatus = {
  state: "off" | "connecting" | "online" | "error";
  error: string | null;
  bot: string | null;
  /** Link para sumar el bot a un servidor. */
  invite: string | null;
  /** Donde esta sonando: "Servidor · canal". */
  channel: string | null;
};

export type Bootstrap = {
  settings: Settings;
  songs: Song[];
  state: PlayerState;
  position: number;
  engine: boolean;
  scanning: boolean;
  haStatus: string;
  discord: DiscordStatus;
  downloads: DownloadJob[];
  update: UpdateInfo | null;
  version: string;
  userdata: UserData;
  sync: SyncReport;
  together: TogetherStatus;
};

export type Control =
  | { type: "toggle" }
  | { type: "play" }
  | { type: "pause" }
  | { type: "next" }
  | { type: "previous" }
  | { type: "seek"; value: number }
  | { type: "volume"; value: number }
  | { type: "shuffle"; value: boolean }
  | { type: "repeat"; value: string }
  | { type: "playFolder"; value: string };

export const api = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  rescan: () => invoke("rescan"),
  playIds: (ids: number[], start: number, context: string) => invoke("play_ids", { ids, start, context }),
  playSongs: (songs: Song[], start: number, context: string) => invoke("play_songs", { songs, start, context }),
  control: (control: Control) => invoke("player_control", { control }),
  enqueue: (song: Song, next: boolean) => invoke("enqueue", { song, next }),
  queue: () => invoke<QueueView>("queue_get"),
  queueAction: (action: "jump" | "remove" | "move" | "clear", index = 0, to?: number) =>
    invoke("queue_action", { action, index, to }),
  saveSettings: (settings: Settings) => invoke("settings_set", { settings }),
  /** Las salidas de audio conectadas (vacio hasta que arranca mpv). */
  audioDevices: () => invoke<AudioDevice[]>("audio_devices"),
  /** El aviso al pedir confirmacion; suena desde Rust (ver alert.rs). */
  alertSound: () => invoke("alert_sound"),
  ytSearch: (query: string) => invoke<Song[]>("yt_search", { query }),
  ytInspect: (url: string) => invoke<LinkInfo>("yt_inspect", { url }),
  ytPrepare: () => invoke("yt_prepare"),
  ytDownload: (url: string, title: string, thumb: string | null, folder: string, playlist: boolean) =>
    invoke<number>("yt_download", { url, title, thumb, folder, playlist }),
  clearDownloads: () => invoke("downloads_clear"),
  openMini: () => invoke("mini_open"),
  showMain: () => invoke("main_show"),
  windowReady: (label: "main" | "mini") => invoke("window_ready", { label }),
  quit: () => invoke("quit"),
  pauseShortcuts: (paused: boolean) => invoke("shortcuts_pause", { paused }),
  checkUpdate:() => invoke<string | null>("check_update"),
  updateNow: () => invoke("update_now"),
  /** Aplica un cambio a las listas o bajas. Devuelve el id de la lista tocada. */
  userdataEdit: (op: UserOp) => invoke<string | null>("userdata_edit", { op }),
  syncNow: () => invoke("sync_now"),
  /** Entra o sale de la sala de escuchar juntos. */
  togetherSet: (on: boolean) => invoke<TogetherStatus>("together_set", { on }),
  /** Agrega a la cola de la sala: suena para todos. */
  togetherAdd: (song: Song) => invoke<void>("together_add", { song }),
  togetherRemove: (id: number) => invoke<void>("together_remove", { id }),
};

/** URL de la tapa: la miniatura remota o la embebida (servida por Rust). */
export function coverUrl(song: Song | null | undefined): string | null {
  if (!song) return null;
  if (song.thumb) return song.thumb;
  if (song.hasCover) return convertFileSrc(String(song.id), "cover");
  return null;
}

export function fileUrl(path: string): string {
  return convertFileSrc(path);
}

export { isUrl } from "@haze/ui/format";
