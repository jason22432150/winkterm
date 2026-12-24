"use client";

import { useCallback, useEffect, useRef, useState } from "react";
import { getApiBaseUrl, getVncWsBaseUrl } from "@/lib/config";
import { getAccessKey } from "@/lib/auth";
import { useI18n } from "@/lib/i18n";
import { vncEndpoints, vncScope, vncSocketUrl } from "./rustTransport";
import "./VNCViewer.css";

type Rfb = InstanceType<typeof import("@novnc/novnc").default>;
type Props = { sessionId: string; credentialId: string; port: number; isActive: boolean; isCompact?: boolean };
type Status = "idle" | "connecting" | "connected" | "error";

export default function RustVNCViewer({ sessionId, credentialId, port, isActive, isCompact = false }: Props) {
  const { t } = useI18n();
  const screen = useRef<HTMLDivElement>(null);
  const current = useRef<Rfb | null>(null);
  const request = useRef<AbortController | null>(null);
  const timer = useRef<number | null>(null);
  const generation = useRef(0);
  const [password, setPassword] = useState("");
  const [status, setStatus] = useState<Status>("idle");
  const [message, setMessage] = useState("");
  const [fit, setFit] = useState(true);
  const [viewOnly, setViewOnly] = useState(false);
  const [remoteResize, setRemoteResize] = useState(false);

  const stop = useCallback(() => {
    ++generation.current;
    request.current?.abort();
    request.current = null;
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
    const rfb = current.current;
    current.current = null;
    try {
      if (rfb) { rfb.resizeSession = false; rfb.disconnect(); }
    } catch { /* already closed */ }
    // noVNC owns children of this dedicated node, not the React overlay.
    screen.current?.replaceChildren();
  }, []);

  useEffect(() => {
    setPassword("");
    setStatus("idle");
    setMessage("");
    return stop;
  }, [isActive, sessionId, credentialId, port, stop]);

  const connect = async () => {
    if (!isActive || !screen.current || request.current || current.current) return;
    stop();
    const gen = generation.current;
    const node = screen.current;
    const abort = new AbortController();
    request.current = abort;
    const secret = password;
    setPassword("");
    setStatus("connecting");
    setMessage("");
    setFit(true);
    setViewOnly(false);
    setRemoteResize(false);
    const live = () => generation.current === gen && !abort.signal.aborted && screen.current === node;
    const fail = (reason: string) => {
      if (!live()) return;
      stop();
      setMessage(reason);
      setStatus("error");
    };
    timer.current = window.setTimeout(() => fail(t("vnc.connectionFailed")), 35000);
    try {
      const scope = vncScope(sessionId, credentialId, port);
      const endpoints = vncEndpoints(window.location.href, getApiBaseUrl(), getVncWsBaseUrl());
      const key = getAccessKey();
      if (!key) throw new Error("Authentication required");
      // Load the library before requesting the short-lived capability.
      const { default: RFB } = await import("@novnc/novnc");
      if (!live()) return;
      if (getAccessKey() !== key || vncEndpoints(window.location.href, getApiBaseUrl(), getVncWsBaseUrl()).ticketUrl !== endpoints.ticketUrl) {
        throw new Error("Backend or login changed");
      }
      const response = await fetch(endpoints.ticketUrl, {
        method: "POST", headers: { "Content-Type": "application/json", "X-Access-Key": key },
        body: JSON.stringify(scope), signal: abort.signal,
        cache: "no-store", credentials: "same-origin", redirect: "error",
      });
      if (!live()) return;
      if (!response.ok) throw new Error("Ticket unavailable");
      const data = await response.json() as { ticket?: unknown; expires_in_seconds?: unknown };
      if (!live()) return;
      const latest = vncEndpoints(window.location.href, getApiBaseUrl(), getVncWsBaseUrl());
      if (getAccessKey() !== key || latest.ticketUrl !== endpoints.ticketUrl ||
          latest.socketBase !== endpoints.socketBase || data.expires_in_seconds !== 30) {
        throw new Error("Ticket context changed");
      }
      const url = vncSocketUrl(endpoints.socketBase, scope, data.ticket);
      const rfb = new RFB(node, url, { shared: true, credentials: secret ? { password: secret } : undefined });
      current.current = rfb;
      const owns = () => live() && current.current === rfb;
      rfb.scaleViewport = true;
      rfb.clipViewport = isCompact;
      rfb.focusOnClick = true;
      rfb.viewOnly = false;
      rfb.resizeSession = false;
      rfb.addEventListener("connect", () => {
        if (!owns()) return;
        if (timer.current !== null) window.clearTimeout(timer.current);
        timer.current = null;
        request.current = null;
        setStatus("connected");
      });
      rfb.addEventListener("securityfailure", () => { if (owns()) fail(t("vnc.authFailed")); });
      rfb.addEventListener("credentialsrequired", () => {
        // Ask for a new explicit attempt, never keep retrying credentials.
        if (owns()) fail(t("vnc.passwordRequired"));
      });
      rfb.addEventListener("disconnect", () => { if (owns()) fail(t("vnc.disconnected")); });
    } catch {
      // Never print raw exceptions, RFB reasons, URLs, tokens or passwords.
      fail(t("vnc.connectionFailed"));
    }
  };

  const changeFit = () => {
    const rfb = current.current;
    if (!rfb || status !== "connected") return;
    const next = !fit;
    rfb.scaleViewport = next;
    setFit(next);
  };

  const changeViewOnly = () => {
    const rfb = current.current;
    if (!rfb || status !== "connected") return;
    const next = !viewOnly;
    if (next) {
      rfb.resizeSession = false;
      setRemoteResize(false);
    }
    rfb.viewOnly = next;
    setViewOnly(next);
  };

  const changeRemoteResize = () => {
    const rfb = current.current;
    if (!rfb || status !== "connected" || viewOnly) return;
    const next = !remoteResize;
    // noVNC negotiates ExtendedDesktopSize support and sends at most one
    // outstanding request. This is an opt-in request, not a success claim.
    rfb.resizeSession = next;
    setRemoteResize(next);
  };

  return (
    <div className={`vnc-container rust-vnc-container${isCompact ? " vnc-container-mobile" : ""}`} data-rust-vnc="true">
      {status === "connected" && (
        <div className="rust-vnc-toolbar" role="group" aria-label={t("vnc.displayControls")}>
          <button type="button" data-vnc-action="fit" aria-pressed={fit} onClick={changeFit}>{t("vnc.fit")}</button>
          <button type="button" data-vnc-action="view-only" aria-pressed={viewOnly} onClick={changeViewOnly}>{t("vnc.viewOnly")}</button>
          <button type="button" data-vnc-action="resize" aria-pressed={remoteResize} disabled={viewOnly}
            title={t("vnc.remoteResizeHint")} onClick={changeRemoteResize}>{t("vnc.remoteResize")}</button>
          <button type="button" onClick={() => { stop(); setStatus("idle"); setMessage(""); }}>{t("vnc.disconnectAction")}</button>
        </div>
      )}
      <div ref={screen} className="rust-vnc-screen" />
      {status !== "connected" && (
        <div className={`vnc-overlay${status === "error" ? " vnc-overlay-error" : ""}`}>
          <p className="vnc-overlay-text" role="status">
            {status === "connecting" ? t("vnc.connecting") : message || t("vnc.connect")}
          </p>
          {status === "connecting" ? (
            <button type="button" className="vnc-reconnect-btn" onClick={() => { stop(); setStatus("idle"); }}>{t("vnc.disconnected")}</button>
          ) : (
            <>
              <label>{t("vnc.password")}
                <input type="password" autoComplete="off" value={password} maxLength={1024}
                  onChange={e => setPassword(e.target.value)} />
              </label>
              <button type="button" className="vnc-reconnect-btn" disabled={!isActive}
                onClick={() => void connect()}>{status === "error" ? t("vnc.reconnect") : t("vnc.connect")}</button>
            </>
          )}
        </div>
      )}
    </div>
  );
}
