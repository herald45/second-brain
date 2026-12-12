// Offline capture: each note waits in IndexedDB (one record per note, its own
// id) until the server answers. The server writes one file per id, so sending
// a note twice is harmless.

export interface QueuedFile {
  name: string;
  mime: string;
  data: string; // base64
}
export interface QueuedNote {
  id: string;
  text: string;
  created_at: string;
  attachments: QueuedFile[];
  error?: string;
}

const DB = "sb-capture";
const STORE = "notes";

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const r = indexedDB.open(DB, 1);
    r.onupgradeneeded = () => r.result.createObjectStore(STORE, { keyPath: "id" });
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}

async function tx<T>(mode: IDBTransactionMode, run: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await open();
  return new Promise((resolve, reject) => {
    const req = run(db.transaction(STORE, mode).objectStore(STORE));
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

export const pending = () => tx<QueuedNote[]>("readonly", (s) => s.getAll() as IDBRequest<QueuedNote[]>);
export const put = (n: QueuedNote) => tx("readwrite", (s) => s.put(n));
export const remove = (id: string) => tx("readwrite", (s) => s.delete(id));

export function toBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result).split(",", 2)[1] ?? "");
    r.onerror = () => reject(r.error);
    r.readAsDataURL(file);
  });
}

let flushing: Promise<number> | null = null;

/** Send every waiting note; returns how many are still waiting. */
export function flush(token: string): Promise<number> {
  if (flushing) return flushing;
  flushing = (async () => {
    for (const n of await pending()) {
      if (n.error) continue;
      try {
        const res = await fetch("/v1/capture", {
          method: "POST",
          headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
          body: JSON.stringify(n),
        });
        if (res.ok) await remove(n.id);
        else if (res.status === 400) {
          // Refused for good (empty, too large): kept with the reason, not resent in a loop.
          const e = await res.json().catch(() => ({}));
          await put({ ...n, error: e.error ?? "refusée" });
        } else break; // 401, 5xx: try again later
      } catch {
        break; // offline
      }
    }
    return (await pending()).filter((n) => !n.error).length;
  })().finally(() => (flushing = null));
  return flushing;
}
