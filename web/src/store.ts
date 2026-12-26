import type { SavedSession } from "./types";

/**
 * The words of past meetings, kept in this browser (IndexedDB) and nowhere else. Never the audio.
 * Skjald Cloud holds a result for 24 hours only, so this is the one copy a person has after pickup.
 */
const DB = "skjald-web";
const STORE = "sessions";

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB, 1);
    req.onupgradeneeded = () => req.result.createObjectStore(STORE, { keyPath: "id" });
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error("Could not open browser storage."));
  });
}

async function run<T>(mode: IDBTransactionMode, f: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await open();
  try {
    return await new Promise<T>((resolve, reject) => {
      const req = f(db.transaction(STORE, mode).objectStore(STORE));
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error ?? new Error("Browser storage failed."));
    });
  } finally {
    db.close();
  }
}

export const sessions = {
  async list(): Promise<SavedSession[]> {
    const all = await run("readonly", (s) => s.getAll() as IDBRequest<SavedSession[]>);
    return all.sort((a, b) => b.createdAt.localeCompare(a.createdAt));
  },
  get: (id: string) => run("readonly", (s) => s.get(id) as IDBRequest<SavedSession | undefined>),
  put: (session: SavedSession) => run("readwrite", (s) => s.put(session)).then(() => undefined),
  remove: (id: string) => run("readwrite", (s) => s.delete(id)).then(() => undefined),
  /** Shared desktops: signing out leaves no meetings behind in this browser. */
  clear: () => run("readwrite", (s) => s.clear()).then(() => undefined),
};

const TOKEN = "skjald.web.session";

/**
 * The sign-in token lives in this browser's localStorage, tied to the address it came from.
 * A different server address means a different service: the token is not sent there.
 */
export const tokenStore = {
  read(server: string): { token: string; email: string | null } | null {
    try {
      const v = JSON.parse(localStorage.getItem(TOKEN) ?? "null") as { server: string; token: string; email: string | null } | null;
      return v && v.server === server && v.token ? { token: v.token, email: v.email } : null;
    } catch {
      return null;
    }
  },
  write(server: string, token: string, email: string | null) {
    localStorage.setItem(TOKEN, JSON.stringify({ server, token, email }));
  },
  clear() {
    localStorage.removeItem(TOKEN);
  },
};

/**
 * Everything a sign-out removes from this browser: the token, then the saved meetings.
 * A storage failure never stops the token from being forgotten.
 */
export async function wipeLocalData(
  parts: { token: { clear(): void }; sessions: { clear(): Promise<void> } } = { token: tokenStore, sessions },
): Promise<void> {
  parts.token.clear();
  try {
    await parts.sessions.clear();
  } catch {
    // Storage unavailable: nothing was kept to remove.
  }
}
