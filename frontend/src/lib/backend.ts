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
export function normalizeBackendUrl(value: string, httpsOnly = false): string {
  const raw = value.trim();
  const url = new URL(raw);
  if ((url.protocol !== "http:" && url.protocol !== "https:") ||
      (httpsOnly && (url.protocol !== "https:" || !/^https:\/\/[^/?#\s]+\/?$/i.test(raw))) ||
      url.username || url.password || url.search || url.hash ||
      raw.includes("?") || raw.includes("#") || raw.includes("\\") ||
      url.pathname !== "/") {
    throw new Error("Invalid backend origin");
  }
  return url.origin;
}

/** Stored remote backend base URL (e.g. `https://host:8000`); "" if unset. */
export function isRustAndroid(): boolean {
  if (typeof window === "undefined" || process.env.NEXT_PUBLIC_RUST_ANDROID !== "1") return false;
  const capacitor = (window as Window & { Capacitor?: { getPlatform?: () => string } }).Capacitor;
  return capacitor?.getPlatform?.() === "android";
}

let verifiedAndroidOrigin = "";

/** Anonymous, exact-origin health probe before any credential-bearing calls. */
export async function verifyAndroidBackend(origin: string, currentOrigin: () => string, signal?: AbortSignal) {
  const exact = normalizeBackendUrl(origin, true);
  if (normalizeBackendUrl(currentOrigin(), true) !== exact) throw new Error("Backend changed");
  verifiedAndroidOrigin = "";
  const response = await fetch(new URL("/health", exact), { redirect: "error", credentials: "omit", cache: "no-store", signal });
  if (!response.ok || response.redirected || response.url !== new URL("/health", exact).href) throw new Error("Backend unavailable");
  const health = await response.json();
  if (health?.status !== "ok" || health?.engine !== "rust" || signal?.aborted || normalizeBackendUrl(currentOrigin(), true) !== exact) throw new Error("Rust backend required");
  verifiedAndroidOrigin = exact;
}

/** Force Fetch (no redirect, credentials omitted) for every Android HTTP API request. */
export function androidRequestPolicy(configured: string, actual: string, path: string) {
  const origin = normalizeBackendUrl(configured, true);
  if (origin !== verifiedAndroidOrigin || normalizeBackendUrl(actual, true) !== origin ||
      !path.startsWith("/api/") || path.startsWith("//") || path.includes("\\") ||
      new URL(path, origin).origin !== origin || !new URL(path, origin).pathname.startsWith("/api/")) throw new Error("Unverified Android backend or request");
  return { adapter: "fetch" as const, fetchOptions: { redirect: "error" as const, cache: "no-store" as const }, withCredentials: false };
}

export function getBackendUrl(): string {
  if (typeof window === "undefined") return "";
  return (localStorage.getItem(BACKEND_URL_STORAGE) || "").replace(/\/+$/, "");
}

export function setBackendUrl(url: string): void {
  if (typeof window === "undefined") return;
  verifiedAndroidOrigin = "";
  localStorage.setItem(BACKEND_URL_STORAGE, normalizeBackendUrl(url, isRustAndroid()));
}

export function clearBackendUrl(): void {
  if (typeof window === "undefined") return;
  verifiedAndroidOrigin = "";
  localStorage.removeItem(BACKEND_URL_STORAGE);
}
