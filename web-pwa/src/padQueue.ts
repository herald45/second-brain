// Offline additions to the bloc-notes: each waits in IndexedDB with its own id until the
// server answers. The server writes an id once, so sending one twice is harmless. Adding
// is the only thing done offline: a whole-text edit needs the server (revision check).

export interface QueuedAdd {
  id: string;
  text: string;
  created_at: string;
  error?: string;
}

const DB = "sb-pad";
const STORE = "adds";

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

export const pendingAdds = async () =>
  (await tx<QueuedAdd[]>("readonly", (s) => s.getAll() as IDBRequest<QueuedAdd[]>)).sort((a, b) =>
    a.created_at.localeCompare(b.created_at),
  );
export const putAdd = (a: QueuedAdd) => tx("readwrite", (s) => s.put(a));
export const removeAdd = (id: string) => tx("readwrite", (s) => s.delete(id));

let flushing: Promise<number> | null = null;

/** Send every waiting addition, oldest first; returns how many still wait. */
export function flushAdds(token: string): Promise<number> {
  if (flushing) return flushing;
  flushing = (async () => {
    for (const a of await pendingAdds()) {
      if (a.error) continue;
      try {
        const res = await fetch("/v1/pad/append", {
          method: "POST",
          headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
          body: JSON.stringify({ id: a.id, text: a.text }),
        });
        if (res.ok) await removeAdd(a.id);
        else if (res.status === 400) {
          const e = await res.json().catch(() => ({}));
          await putAdd({ ...a, error: e.error ?? "refusé" });
        } else break; // 401, 5xx: later, keeping the order
      } catch {
        break; // offline
      }
    }
    return (await pendingAdds()).filter((a) => !a.error).length;
  })().finally(() => (flushing = null));
  return flushing;
}
