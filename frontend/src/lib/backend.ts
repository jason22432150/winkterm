/**
 * Runtime backend URL for native (Capacitor) builds.
 *
 * In a packaged Android/iOS app the page origin is `https://localhost`, which
 * has no backend. The user picks a remote WinkTerm backend at runtime; its base
 * URL is persisted here and consumed by `config.ts` (HTTP/WS/VNC resolvers).
 *
 * Empty on desktop/web/dev — those keep their existing same-origin / baked-env
 * resolution.
 */

const BACKEND_URL_STORAGE = "winkterm-backend-url";

/** True when running inside a Capacitor native shell. */
export function isNativeApp(): boolean {
  return (
    typeof window !== "undefined" &&
    !!(window as Window & { Capacitor?: unknown }).Capacitor
  );
}

/** Reject URL credentials, query/fragment and ambiguous non-origin bases.
 * Plain HTTP is retained for legacy personal LAN configurations; Rust SSH
 * credential requests separately enforce HTTPS or explicit loopback HTTP.
 */
export function normalizeBackendUrl(value: string): string {
  const raw = value.trim();
  const url = new URL(raw);
  if ((url.protocol !== "http:" && url.protocol !== "https:") ||
      url.username || url.password || url.search || url.hash ||
      raw.includes("?") || raw.includes("#") || raw.includes("\\") ||
      url.pathname !== "/") {
    throw new Error("Invalid backend origin");
  }
  return url.origin;
}

/** Stored remote backend base URL (e.g. `https://host:8000`); "" if unset. */
export function getBackendUrl(): string {
  if (typeof window === "undefined") return "";
  return (localStorage.getItem(BACKEND_URL_STORAGE) || "").replace(/\/+$/, "");
}

export function setBackendUrl(url: string): void {
  if (typeof window === "undefined") return;
  localStorage.setItem(BACKEND_URL_STORAGE, normalizeBackendUrl(url));
}

export function clearBackendUrl(): void {
  if (typeof window === "undefined") return;
  localStorage.removeItem(BACKEND_URL_STORAGE);
}
