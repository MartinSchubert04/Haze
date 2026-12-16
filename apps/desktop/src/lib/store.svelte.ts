// Estado global de la interfaz. Rust es la fuente de verdad: esto es un espejo que se
// actualiza con los eventos que emite el backend.
import { listen } from "@tauri-apps/api/event";
import { api, type DiscordStatus, type DownloadJob, type List, type PlayerState, type Settings, type Song, type SyncReport, type TogetherStatus, type UpdateInfo, type UserData, type UserOp } from "./api";
import { folderName, sortKey } from "@haze/ui/format";
import { fileKey, listSongs, removedSet, uniqueFiles, visibleLists, visibleSongs } from "@haze/ui/library";
import { prettyShortcut } from "./shortcuts";

export type View =
  | { name: "songs" }
  | { name: "folders" }
  | { name: "folder"; path: string }
  | { name: "lists" }
  | { name: "list"; id: string }
  | { name: "youtube"; query?: string }
  | { name: "downloads" }
  | { name: "queue" }
  | { name: "settings" };

export type Folder = { path: string; name: string; songs: Song[]; coverSong: Song | null };

/** Confirmar algo que borra: el cartel de Haze (ver `ConfirmDialog`), no el de Windows. */
export type Confirm = { title: string; text: string; action: string; resolve: (ok: boolean) => void };

/** Pedir un nombre (lista nueva, renombrar). */
export type NamePrompt = { title: string; value: string; action: string; onSave: (name: string) => void };

const emptyState: PlayerState = {
  song: null,
  playing: false,
  buffering: false,
  duration: 0,
  volume: 70,
  shuffle: false,
  repeat: "all",
  context: "",
  queueVersion: 0,
  position: 0,
  error: null,
};

class Store {
  ready = $state(false);
  engineReady = $state(false);
  version = $state("");
  /** Todo lo que hay en las carpetas, con las dadas de baja. */
  library = $state.raw<Song[]>([]);
  userdata = $state.raw<UserData>({ lists: [], removed: [] });
  sync = $state<SyncReport>({ status: "", at: 0, downloaded: 0, uploaded: 0, failed: 0, error: null });
  syncProgress = $state<{ done: number; total: number } | null>(null);
  together = $state<TogetherStatus>({ state: "off", members: [], uploading: false, current: null, queue: [] });
  namePrompt = $state<NamePrompt | null>(null);
  confirmDialog = $state<Confirm | null>(null);
  settings = $state<Settings | null>(null);
  player = $state<PlayerState>(emptyState);
  scanning = $state(false);
  haStatus = $state("off");
  discord = $state<DiscordStatus>({ state: "off", error: null, bot: null, invite: null, channel: null });
  downloads = $state<DownloadJob[]>([]);
  toolProgress = $state<{ tool: string; progress: number } | null>(null);
  view = $state<View>({ name: "songs" });
  history = $state<View[]>([]);
  search = $state("");
  nowPlayingOpen = $state(false);
  toasts = $state<{ id: number; text: string; kind: "info" | "error" }[]>([]);
  /** Version nueva: bajandose o lista para instalar. Se instala sola si la app esta ociosa. */
  update = $state<UpdateInfo | null>(null);
  /** Link pegado que espera que el usuario elija que hacer. */
  pendingLink = $state<string | null>(null);

  // Posicion interpolada: Rust la manda cada ~400 ms y aca se completa entre medio.
  private posBase = 0;
  private posAt = 0;
  position = $state(0);

  removed = $derived(removedSet(this.userdata));
  /** La biblioteca que se ve: sin las dadas de baja. */
  songs = $derived(visibleSongs(this.library, this.removed));
  lists = $derived(visibleLists(this.userdata));
  folders = $derived.by(() => groupFolders(this.songs));
  /** Una entrada por archivo: lo que muestra "Canciones". Las carpetas usan `songs`. */
  uniqueSongs = $derived(uniqueFiles(this.songs));

  private toastId = 0;

  async init() {
    // Primero se escucha y despues se pide el estado: al reves, lo que Rust avisaba en el
    // medio (la biblioteca que termino de leerse) se perdia y quedaba "buscando musica".
    // Lo que llega por evento antes que el estado es mas nuevo: eso no se pisa.
    const fresh = new Set<string>();
    const got = (key: string) => !this.ready && fresh.add(key);
    /** Temas sueltos que entraron antes del estado: se suman despues de la biblioteca. */
    const added: Song[] = [];
    const addSong = (s: Song) => (this.library = [...this.library.filter((x) => x.id !== s.id), s]);
    await Promise.all([
      listen<PlayerState>("player://state", (e) => {
        got("player");
        const prevErr = this.player.error;
        this.player = e.payload;
        this.setPosition(e.payload.position);
        if (e.payload.error && e.payload.error !== prevErr) this.toast(e.payload.error, "error");
      }),
      listen<{ position: number; duration: number }>("player://position", (e) => {
        got("player");
        this.setPosition(e.payload.position);
      }),
      listen<Song[]>("library://changed", (e) => {
        got("library");
        added.length = 0;
        this.library = e.payload;
      }),
      listen<Song>("library://added", (e) => {
        if (!this.ready) added.push(e.payload);
        addSong(e.payload);
      }),
      listen<UserData>("userdata://changed", (e) => {
        got("userdata");
        this.userdata = e.payload;
      }),
      listen<SyncReport>("sync://status", (e) => {
        got("sync");
        this.sync = e.payload;
        if (e.payload.status !== "running") this.syncProgress = null;
      }),
      listen<{ done: number; total: number }>("sync://progress", (e) => (this.syncProgress = e.payload)),
      listen<TogetherStatus>("together://status", (e) => {
        got("together");
        this.setTogether(e.payload);
      }),
      listen<boolean>("library://scanning", (e) => {
        got("scanning");
        this.scanning = e.payload;
      }),
      listen<Settings>("settings://changed", (e) => {
        got("settings");
        this.settings = e.payload;
      }),
      listen<string>("ha://status", (e) => {
        got("ha");
        this.haStatus = e.payload;
      }),
      listen<DiscordStatus>("discord://status", (e) => {
        got("discord");
        this.discord = e.payload;
      }),
      listen<DownloadJob[]>("downloads://changed", (e) => {
        got("downloads");
        this.downloads = e.payload;
      }),
      listen<string>("downloads://done", (e) => this.toast(`Listo: ${e.payload}`)),
      listen<{ tool: string; progress: number }>("tools://progress", (e) => {
        this.toolProgress = e.payload.progress >= 1 ? null : e.payload;
      }),
      listen<string>("app://error", (e) => this.toast(e.payload, "error")),
      listen("app://ready", () => {
        got("engine");
        this.engineReady = true;
      }),
      listen<UpdateInfo | null>("update://status", (e) => {
        got("update");
        this.update = e.payload;
      }),
      listen<string[]>("shortcuts://taken", (e) => this.toast(`Otro programa ya usa ${e.payload.map(prettyShortcut).join(", ")}`, "error")),
    ]);

    const b = await api.bootstrap();
    this.version = b.version;
    if (!fresh.has("settings")) this.settings = b.settings;
    if (!fresh.has("library")) {
      this.library = b.songs;
      added.forEach(addSong);
    }
    if (!fresh.has("userdata")) this.userdata = b.userdata;
    if (!fresh.has("sync")) this.sync = b.sync;
    if (!fresh.has("together")) this.together = b.together;
    if (!fresh.has("player")) {
      this.player = b.state;
      this.setPosition(b.position);
    }
    if (!fresh.has("scanning")) this.scanning = b.scanning;
    if (!fresh.has("ha")) this.haStatus = b.haStatus;
    if (!fresh.has("discord")) this.discord = b.discord;
    if (!fresh.has("downloads")) this.downloads = b.downloads;
    if (!fresh.has("update")) this.update = b.update;
    if (!fresh.has("engine")) this.engineReady = b.engine;
    this.ready = true;

    setInterval(() => this.tick(), 250);
  }



  /** Avisa quién entra y quién sale de la sala. */
  private setTogether(next: TogetherStatus) {
    const before = this.together;
    if (this.ready && before.state === "on" && next.state === "on") {
      for (const n of next.members.filter((m) => !before.members.includes(m))) this.toast(`${n} se sumó a escuchar juntos`);
      for (const n of before.members.filter((m) => !next.members.includes(m))) this.toast(`${n} dejó de escuchar juntos`);
      // Lo que agregan los demas a la cola de la sala.
      const had = new Set([before.current, ...before.queue].filter((i) => i).map((i) => i!.id));
      for (const i of [next.current, ...next.queue]) if (i && !i.mine && !had.has(i.id)) this.toast(`${i.by} agregó "${i.title}"`);
    }
    this.together = next;
  }

  /** Agrega a la cola de la sala: suena para todos (enseguida si no sonaba nada juntos). */
  async togetherAdd(song: Song) {
    const now = !this.together.current;
    try {
      await api.togetherAdd(song);
      this.toast(now ? "Suena para todos" : "En la cola de juntos");
    } catch (e) {
      console.error(e);
      this.toast("No se pudo agregar a la sala", "error");
    }
  }

  async togetherRemove(id: number) {
    try {
      await api.togetherRemove(id);
    } catch (e) {
      console.error(e);
    }
  }

  async setTogetherOn(on: boolean) {
    try {
      this.setTogether(await api.togetherSet(on));
    } catch (e) {
      this.toast(String(e), "error");
    }
  }

  private setPosition(p: number) {
    this.posBase = p;
    this.posAt = performance.now();
    this.position = p;
  }

  private tick() {
    if (!this.player.playing || this.player.buffering) return;
    const p = this.posBase + (performance.now() - this.posAt) / 1000;
    this.position = this.player.duration > 0 ? Math.min(p, this.player.duration) : p;
  }

  go(view: View) {
    this.history.push(this.view);
    if (this.history.length > 30) this.history.shift();
    this.view = view;
    this.nowPlayingOpen = false;
  }

  back() {
    const prev = this.history.pop();
    if (prev) this.view = prev;
  }

  toast(text: string, kind: "info" | "error" = "info") {
    const id = ++this.toastId;
    this.toasts = [...this.toasts, { id, text, kind }];
    setTimeout(() => (this.toasts = this.toasts.filter((t) => t.id !== id)), kind === "error" ? 7000 : 3500);
  }

  async saveSettings(mut: (s: Settings) => void) {
    if (!this.settings) return;
    const copy = $state.snapshot(this.settings) as Settings;
    mut(copy);
    this.settings = copy;
    await api.saveSettings(copy);
  }

  sortSongs(list: Song[], sort = this.settings?.songSort ?? "title_asc"): Song[] {
    const out = [...list];
    switch (sort) {
      case "title_desc":
        return out.sort((a, b) => sortKey(b.title).localeCompare(sortKey(a.title)));
      case "artist_asc":
        return out.sort((a, b) => sortKey(a.artist || "~").localeCompare(sortKey(b.artist || "~")));
      case "date_desc":
        return out.sort((a, b) => b.mtime - a.mtime);
      case "date_asc":
        return out.sort((a, b) => a.mtime - b.mtime);
      case "duration_desc":
        return out.sort((a, b) => b.durationMs - a.durationMs);
      case "duration_asc":
        return out.sort((a, b) => a.durationMs - b.durationMs);
      default:
        return out.sort((a, b) => sortKey(a.title).localeCompare(sortKey(b.title)));
    }
  }

  // ------------------------------------------------------------------ listas y bajas

  list(id: string): List | undefined {
    return this.lists.find((l) => l.id === id);
  }

  /** Las canciones de la lista que hay en esta PC, en su orden. */
  listSongs(list: List): Song[] {
    return listSongs(list, this.songs);
  }

  async editUser(op: UserOp): Promise<string | null> {
    try {
      return await api.userdataEdit(op);
    } catch (e) {
      this.toast(String(e), "error");
      return null;
    }
  }

  /** Pregunta antes de borrar. Si ya habia otra pregunta abierta, esa queda en "no". */
  confirm(title: string, text: string, action: string): Promise<boolean> {
    this.confirmDialog?.resolve(false);
    return new Promise((resolve) => (this.confirmDialog = { title, text, action, resolve }));
  }

  newList(songs: Song[] = []) {
    this.namePrompt = {
      title: "Nueva lista",
      value: "",
      action: "Crear",
      onSave: async (name) => {
        const id = await this.editUser({ type: "create", name, files: songs.map(fileKey) });
        if (id && songs.length) this.toast(`Agregada a ${name}`);
        else if (id) this.go({ name: "list", id });
      },
    };
  }

  renameList(list: List) {
    this.namePrompt = {
      title: "Renombrar lista",
      value: list.name,
      action: "Guardar",
      onSave: (name) => this.editUser({ type: "rename", id: list.id, name }),
    };
  }

  async deleteList(list: List) {
    const ok = await this.confirm(`¿Borrar "${list.name}"?`, "Las canciones no se borran: solo la lista, en todos los aparatos.", "Borrar");
    if (!ok) return;
    await this.editUser({ type: "delete", id: list.id });
    if (this.view.name === "list" && this.view.id === list.id) this.go({ name: "lists" });
  }

  async addToList(list: List, songs: Song[]) {
    await this.editUser({ type: "add", id: list.id, files: songs.map(fileKey) });
    this.toast(`Agregada a ${list.name}`);
  }

  /** Dar de baja: no se borra el archivo, deja de verse en todos los aparatos. */
  async removeSongs(songs: Song[]) {
    await this.editUser({ type: "setRemoved", files: songs.map((s) => [fileKey(s), s.title]), removed: true });
    this.toast(songs.length === 1 ? `Dada de baja: ${songs[0].title}. Se restaura en Ajustes.` : "Dadas de baja. Se restauran en Ajustes.");
  }

  async restore(file: number) {
    await this.editUser({ type: "setRemoved", files: [[file, ""]], removed: false });
  }

  play(list: Song[], index: number, context: string) {
    const local = list.every((s) => s.kind === "local");
    if (local) api.playIds(list.map((s) => s.id), index, context);
    else api.playSongs(list, index, context);
  }
}

function groupFolders(songs: Song[]): Folder[] {
  const map = new Map<string, Song[]>();
  for (const s of songs) {
    const l = map.get(s.folder);
    if (l) l.push(s);
    else map.set(s.folder, [s]);
  }
  return [...map.entries()].map(([path, list]) => ({
    path,
    name: folderName(path),
    songs: list,
    coverSong: list.find((s) => s.hasCover) ?? null,
  }));
}

export const store = new Store();
