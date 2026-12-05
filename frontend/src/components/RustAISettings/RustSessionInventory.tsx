"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { useBackendEngine } from "@/lib/backendEngine";
import { getAccessKey } from "@/lib/auth";
import { getApiBaseUrl } from "@/lib/config";
import { chatApiOrigin, chatEngine } from "@/lib/chatTransport";
import { assertSafeTransport } from "@/components/RustSSHPanel/credentialAuth";
import { useI18n } from "@/lib/i18n";

type Session = { id: string; type: "local" | "ssh" };
type Status = "idle" | "loading" | "ready" | "denied" | "error";

function parseSessions(value: unknown): Session[] {
  if (!value || typeof value !== "object" || !("sessions" in value) ||
      !Array.isArray(value.sessions)) throw new Error("Invalid session inventory");
  const seen = new Set<string>();
  return value.sessions.map((item: unknown): Session => {
    if (!item || typeof item !== "object") throw new Error("Invalid session");
    const row = item as Record<string, unknown>;
    if (typeof row.id !== "string" || !/^[A-Za-z0-9_-]{1,80}$/.test(row.id) ||
        row.session_id !== row.id || row.user_visible !== true ||
        (row.type !== "local" && row.type !== "ssh") || seen.has(row.id))
      throw new Error("Invalid session metadata");
    seen.add(row.id);
    return { id: row.id, type: row.type };
  }).sort((a, b) => a.type.localeCompare(b.type) || a.id.localeCompare(b.id));
}

export default function RustSessionInventory() {
  const backend = useBackendEngine();
  const { locale } = useI18n();
  const tr = (en: string, zh: string) => locale === "zh" ? zh : en;
  const [status, setStatus] = useState<Status>("idle");
  const [sessions, setSessions] = useState<Session[]>([]);
  const scope = useRef<{ origin: string; key: string } | null>(null);
  const pending = useRef<AbortController | null>(null);
  const [automatic, setAutomatic] = useState(false);
  const [updatedAt, setUpdatedAt] = useState<number | null>(null);

  useEffect(() => {
    scope.current = { origin: backend.origin, key: getAccessKey() };
    const invalidate = (event: StorageEvent) => {
      if (event.key !== null && event.key !== "winkterm-access-key" &&
          event.key !== "winkterm-backend-url") return;
      pending.current?.abort();
      scope.current = null;
      setAutomatic(false);
      setUpdatedAt(null);
      setSessions([]);
      setStatus("error");
    };
    window.addEventListener("storage", invalidate);
    return () => {
      window.removeEventListener("storage", invalidate);
      scope.current = null;
      pending.current?.abort();
      pending.current = null;
    };
  }, [backend]);

  const refresh = useCallback(async () => {
    if (pending.current || backend.engine !== "rust" || !scope.current) return;
    const controller = new AbortController();
    pending.current = controller;
    setSessions([]);
    setUpdatedAt(null);
    setStatus("loading");
    const timer = window.setTimeout(() => controller.abort(), 10000);
    const captured = scope.current;
    const guard = () => {
      const configured = getApiBaseUrl();
      assertSafeTransport(window.location.href, configured, backend.origin);
      if (!captured || scope.current !== captured || captured.key !== getAccessKey() ||
          chatApiOrigin(window.location.href, configured, backend.origin) !== captured.origin)
        throw new Error("Session identity changed");
    };
    try {
      guard();
      const health = await fetch(new URL("/health", backend.origin), {
        signal: controller.signal, credentials: "omit", redirect: "error", cache: "no-store",
      });
      if (!health.ok || chatEngine(await health.json()) !== "rust") throw new Error("Backend unavailable");
      guard();
      const response = await fetch(new URL("/api/sessions", backend.origin), {
        signal: controller.signal, credentials: "omit", redirect: "error", cache: "no-store",
        headers: captured?.key ? { "X-Access-Key": captured.key } : {},
      });
      guard();
      if (controller.signal.aborted) throw new Error("Request aborted");
      if (response.status === 401 || response.status === 403) {
        setAutomatic(false);
        setStatus("denied");
        return;
      }
      if (!response.ok) throw new Error("Inventory unavailable");
      const rows = parseSessions(await response.json());
      guard();
      if (controller.signal.aborted) throw new Error("Request aborted");
      setSessions(rows);
      setUpdatedAt(Date.now());
      setStatus("ready");
    } catch {
      if (pending.current === controller && scope.current === captured) {
        setSessions([]);
        setAutomatic(false);
        setStatus("error");
      }
    } finally {
      window.clearTimeout(timer);
      if (pending.current === controller) pending.current = null;
    }
  }, [backend]);

  useEffect(() => {
    if (!automatic) return;
    const tick = () => {
      if (document.visibilityState === "visible") void refresh();
    };
    tick();
    const timer = window.setInterval(tick, 5000);
    document.addEventListener("visibilitychange", tick);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", tick);
    };
  }, [automatic, refresh]);

  return <section aria-label={tr("Rust session inventory", "Rust 工作階段清單")} data-rust-session-inventory data-status={status}>
    <h3>{tr("Terminal sessions", "終端機工作階段")}</h3>
    <p>{tr("Read-only snapshot of visible live terminals. No reconnect or close action.", "唯讀快照，只顯示可見的存活終端機，不會重新連線或關閉。")}</p>
    <button type="button" className="settings-btn settings-btn-secondary" disabled={status === "loading"}
      onClick={() => void refresh()}>{tr("Refresh terminal sessions", "重新整理終端機工作階段")}</button>
    <label><input type="checkbox" data-session-auto-refresh checked={automatic}
      disabled={status === "loading" && !automatic}
      onChange={event => setAutomatic(event.target.checked)} /> {tr("Auto-refresh every 5 seconds", "每 5 秒自動重新整理")}</label>
    {updatedAt !== null && <p>{tr("Last refreshed: ", "最後更新：")}{new Date(updatedAt).toLocaleTimeString()}</p>}
    <p role="status">{status === "idle" ? tr("Refresh to view sessions.", "請重新整理以查看工作階段。") :
      status === "loading" ? tr("Loading…", "讀取中…") :
      status === "denied" ? tr("Session access denied.", "沒有工作階段查詢權限。") :
      status === "error" ? tr("Session inventory unavailable. Reopen settings if identity changed.", "無法讀取工作階段；若身分已變更，請重新開啟設定。") :
      tr("Visible sessions: ", "可見工作階段：") + sessions.length}</p>
    {status === "ready" && <ul>{sessions.map(row => <li key={row.id} data-session-id={row.id}>
      {row.type === "local" ? tr("Local", "本機") : "SSH"} — {row.id}
    </li>)}</ul>}
  </section>;
}
