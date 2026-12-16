export function time(seconds: number): string {
  if (!isFinite(seconds) || seconds < 0) seconds = 0;
  const s = Math.floor(seconds);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const ss = String(s % 60).padStart(2, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${ss}` : `${m}:${ss}`;
}

export function folderName(path: string): string {
  return path.split("/").filter(Boolean).pop() ?? path;
}

export function plural(n: number, one: string, many: string): string {
  return `${n.toLocaleString("es-AR")} ${n === 1 ? one : many}`;
}

/** Como en la app de Android: lo que empieza con letra va primero, lo raro al final. */
export function sortKey(text: string): string {
  const t = text
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase()
    .trim();
  return /^[a-z0-9]/.test(t) ? t : "￿" + t;
}

export function indexLetter(text: string): string {
  const c = sortKey(text)[0];
  if (!c || c === "￿") return "#";
  return /[a-z]/.test(c) ? c.toUpperCase() : "#";
}

export function normalizeSearch(text: string): string {
  return text
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .toLowerCase();
}

/** Si lo escrito es un link (para abrirlo en vez de buscarlo). */
export function isUrl(text: string): boolean {
  return /^https?:\/\/\S+$/i.test(text.trim());
}

/** Cómo va escuchar juntos, en una línea. */
export function togetherLine(t: { state: string; members: string[]; uploading: boolean }): string {
  switch (t.state) {
    case "connecting":
      return "Buscando la sala…";
    case "away":
      return "No se encontró la sala: se sigue intentando";
    case "on": {
      const who = t.members.length ? `Escuchando con ${t.members.join(", ")}` : "En la sala, esperando a alguien";
      return t.uploading ? `${who} · pasándoles el tema` : who;
    }
    default:
      return "Apagado";
  }
}

/** Las direcciones del server de sincronizar (separadas por comas en `settings.json`) en
 * dos: la de la red de casa (una IP privada) y la de fuera (Tailscale). */
export function splitServers(server: string): { home: string; remote: string } {
  const all = server.split(/[,;\s]+/).filter(Boolean);
  const local = (a: string) => /^(https?:\/\/)?(192\.168\.|10\.|172\.(1[6-9]|2\d|3[01])\.|localhost)/i.test(a);
  let home = all.filter(local);
  if (!home.length && all.length > 1) home = all.slice(0, 1);
  return { home: home.join(", "), remote: all.filter((a) => !home.includes(a)).join(", ") };
}

/** Lo contrario de `splitServers`: las dos, como se guardan. */
export function joinServers(home: string, remote: string): string {
  return [home.trim(), remote.trim()].filter(Boolean).join(", ");
}
