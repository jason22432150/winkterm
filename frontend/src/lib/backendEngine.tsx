"use client";

import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import axios from "./axios";
import { getApiBaseUrl } from "./config";
import { isRustAndroid } from "./backend";
import { clearAccessKey } from "./auth";
import { chatApiOrigin, chatEngine, type ChatEngine } from "./chatTransport";
import { useI18n } from "./i18n";

type Backend = { engine: Exclude<ChatEngine, "unknown">; origin: string };
const BackendContext = createContext<Backend | null>(null);

export function useBackendEngine(): Backend {
  const value = useContext(BackendContext);
  if (!value) throw new Error("Backend identity not established");
  return value;
}

// Mount the workspace only after a credential-free, non-redirecting health
// probe identifies the exact configured HTTP origin. Unknown is not Python.
export function BackendEngineGate({ children }: { children: ReactNode }) {
  const { t } = useI18n();
  const [backend, setBackend] = useState<Backend | null>(null);
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    const abort = new AbortController();
    let timer: number | undefined;
    const currentOrigin = () => chatApiOrigin(window.location.href, getApiBaseUrl(), axios.defaults.baseURL || "");
    const verify = async () => {
      try {
        const origin = currentOrigin();
        timer = window.setTimeout(() => { abort.abort(); setFailed(true); }, 10000);
        const response = await fetch(new URL("/health", origin), {
          signal: abort.signal, credentials: "omit", redirect: "error", cache: "no-store",
        });
        if (!response.ok) throw new Error("Backend unavailable");
        const engine = chatEngine(await response.json());
        if (isRustAndroid() && engine !== "rust") throw new Error("Rust backend required");
        if (currentOrigin() !== origin) throw new Error("Backend changed");
        if (!abort.signal.aborted) setBackend({ engine, origin });
      } catch {
        if (!abort.signal.aborted) setFailed(true);
      } finally {
        if (timer !== undefined) window.clearTimeout(timer);
      }
    };
    const storageChanged = (event: StorageEvent) => {
      if (event.key !== null && event.key !== "winkterm-backend-url") return;
      // Other tabs changing the backend must not leave old engine-specific
      // controls mounted. A reload recreates the existing HTTP client.
      abort.abort();
      setBackend(null);
      setFailed(true);
    };
    window.addEventListener("storage", storageChanged);
    void verify();
    return () => {
      abort.abort();
      if (timer !== undefined) window.clearTimeout(timer);
      window.removeEventListener("storage", storageChanged);
    };
  }, [attempt]);

  if (!backend) return <div role="status" style={{padding:24}} aria-busy={!failed}>
    <p>{t(failed ? "backend.unavailable" : "backend.detecting")}</p>
    {failed && <button type="button" onClick={() => {
      // Retry the same configured origin; changed origin requires reload.
      try { chatApiOrigin(window.location.href, getApiBaseUrl(), axios.defaults.baseURL || ""); }
      catch {
        // A cross-tab configuration change might have left a key from the
        // old backend in shared storage. Never reuse it on the new origin.
        clearAccessKey();
        window.location.reload();
        return;
      }
      setFailed(false);
      setAttempt(value => value + 1);
    }}>{t("auth.retry")}</button>}
  </div>;
  return <BackendContext.Provider value={backend}>{children}</BackendContext.Provider>;
}
