/**
 * Where Skjald Cloud lives. Never hard-coded: the first of these that is set wins.
 *  1. the address a person typed in Settings (kept in this browser),
 *  2. "server" in /config.json, which whoever hosts the web app edits without a rebuild,
 *  3. VITE_SKJALD_CLOUD_URL, set when the app was built.
 */
const KEY = "skjald.web.server";

/** "https://cloud.example.com/" -> "https://cloud.example.com". Null when it is not a http(s) address. */
export function normalizeServer(input: string): string | null {
  const text = input.trim();
  if (!text) return null;
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(text) && !/^https?:\/\//i.test(text)) return null;
  try {
    const url = new URL(/^https?:\/\//i.test(text) ? text : `https://${text}`);
    if (url.protocol !== "https:" && url.protocol !== "http:") return null;
    return `${url.origin}${url.pathname.replace(/\/+$/, "")}`;
  } catch {
    return null;
  }
}

export function savedServer(storage: Pick<Storage, "getItem"> = localStorage): string | null {
  return normalizeServer(storage.getItem(KEY) ?? "");
}

export function saveServer(url: string | null, storage: Pick<Storage, "setItem" | "removeItem"> = localStorage): void {
  if (url) storage.setItem(KEY, url);
  else storage.removeItem(KEY);
}

/** The address from /config.json or the build, ignoring the one saved in this browser. */
export async function hostedServer(fetchImpl: typeof fetch = fetch): Promise<string | null> {
  try {
    const res = await fetchImpl("/config.json", { cache: "no-store" });
    if (res.ok) {
      const body = (await res.json()) as { server?: unknown };
      const fromFile = typeof body.server === "string" ? normalizeServer(body.server) : null;
      if (fromFile) return fromFile;
    }
  } catch {
    // No config file (or not JSON): fall back to the build.
  }
  return normalizeServer(String(import.meta.env.VITE_SKJALD_CLOUD_URL ?? ""));
}

export async function resolveServer(): Promise<string | null> {
  return savedServer() ?? (await hostedServer());
}
