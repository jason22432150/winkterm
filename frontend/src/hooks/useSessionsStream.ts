"use client";

import { useEffect, useRef } from "react";
import { getApiBaseUrl } from "@/lib/config";
import { getAccessKey } from "@/lib/auth";
import { chatApiOrigin, chatEngine } from "@/lib/chatTransport";
import { useBackendEngine } from "@/lib/backendEngine";

export interface SessionInfo {
  id: string;
  type: "local" | "ssh";
  connection_id: string | null;
  title: string;
  name: string;
  host: string | null;
  port: number | null;
  username: string | null;
  user_visible: boolean;
  transient: boolean;
  created_by: string;
  is_user_active: boolean;
}

interface Options {
  onCreated: (s: SessionInfo) => void;
  onClosed: (sessionId: string) => void;
  onSnapshot?: (sessions: SessionInfo[]) => void;
  /** Fired when a reconnect is scheduled (transient disconnect). */
  onReconnecting?: () => void;
  /** Fired when the reconnect budget is exhausted (live updates are now off). */
  onMaxReconnectFailed?: () => void;
}

const RECONNECT_DELAY_MS = 2000;
const MAX_RECONNECT_ATTEMPTS = 10;

/** SSE subscription to backend session lifecycle events with auto-reconnect. */
export function useSessionsStream({
  onCreated,
  onClosed,
  onSnapshot,
  onReconnecting,
  onMaxReconnectFailed,
}: Options): void {
  const backend = useBackendEngine();
  const handlersRef = useRef({ onCreated, onClosed, onSnapshot, onReconnecting, onMaxReconnectFailed });
  handlersRef.current = { onCreated, onClosed, onSnapshot, onReconnecting, onMaxReconnectFailed };

  useEffect(() => {
    if (backend.engine !== "python") return;
    const key = getAccessKey();
    const current = () => {
      try { return getAccessKey() === key &&
        chatApiOrigin(window.location.href, getApiBaseUrl(), backend.origin) === backend.origin; }
      catch { return false; }
    };
    let es: EventSource | null = null;
    let stopped = false;
    let reconnectTimer: number | null = null;
    let reconnectAttempts = 0;

    let healthAbort: AbortController | null = null;

    const connect = async () => {
      if (stopped || !current()) return;
      // Rust does not implement the legacy session EventSource endpoint.
      // Do not send a permanent access key in a query string until the
      // backend has positively identified itself as legacy Python.
      let origin: string;
      try {
        origin = backend.origin;
        {
          const abort = new AbortController();
          healthAbort = abort;
          const timer = window.setTimeout(() => abort.abort(), 10000);
          try {
            const response = await fetch(new URL("/health", origin), {
              signal: abort.signal, credentials: "omit", cache: "no-store", redirect: "error",
            });
            if (!response.ok) throw new Error("Session backend health unavailable");
            const engine = chatEngine(await response.json());
            if (stopped) return;
            if (engine !== "python") return;
          } finally {
            window.clearTimeout(timer);
            if (healthAbort === abort) healthAbort = null;
          }
        }
      } catch {
        if (!stopped) scheduleReconnect();
        return;
      }
      if (stopped || !current()) return;
      const url = new URL("/api/sessions/stream", backend.origin);
      if (key) url.searchParams.set("key", key);
      try {
        es = new EventSource(url.href);
      } catch (e) {
        console.error("[sessions-stream] open failed:", e);
        scheduleReconnect();
        return;
      }

      es.addEventListener("snapshot", (ev) => {
        try {
          const data = JSON.parse((ev as MessageEvent).data) as { sessions: SessionInfo[] };
          handlersRef.current.onSnapshot?.(data.sessions || []);
        } catch (e) {
          console.error("[sessions-stream] snapshot parse:", e);
        }
      });

      es.addEventListener("session_created", (ev) => {
        try {
          const data = JSON.parse((ev as MessageEvent).data) as { session: SessionInfo };
          if (data.session) handlersRef.current.onCreated(data.session);
        } catch (e) {
          console.error("[sessions-stream] created parse:", e);
        }
      });

      es.addEventListener("session_closed", (ev) => {
        try {
          const data = JSON.parse((ev as MessageEvent).data) as { session_id: string };
          if (data.session_id) handlersRef.current.onClosed(data.session_id);
        } catch (e) {
          console.error("[sessions-stream] closed parse:", e);
        }
      });

      es.addEventListener("heartbeat", () => {});

      es.onerror = () => {
        if (es) {
          es.close();
          es = null;
        }
        scheduleReconnect();
      };
    };

    const scheduleReconnect = () => {
      if (stopped || !current()) return;
      if (reconnectTimer) return;
      if (reconnectAttempts >= MAX_RECONNECT_ATTEMPTS) {
        console.warn("[sessions-stream] max reconnect attempts reached, giving up");
        handlersRef.current.onMaxReconnectFailed?.();
        return;
      }
      reconnectAttempts++;
      handlersRef.current.onReconnecting?.();
      reconnectTimer = window.setTimeout(() => {
        reconnectTimer = null;
        connect();
      }, RECONNECT_DELAY_MS);
    };

    connect();

    return () => {
      stopped = true;
      healthAbort?.abort();
      if (reconnectTimer) {
        clearTimeout(reconnectTimer);
        reconnectTimer = null;
      }
      if (es) {
        es.close();
        es = null;
      }
    };
  }, [backend]);
}
