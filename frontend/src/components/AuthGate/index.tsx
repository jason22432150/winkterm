"use client";

import { useState, useEffect, useCallback, ReactNode } from "react";
import axios from "@/lib/axios";
import { setAccessKey, clearAccessKey, getAccessKey, discardLegacyAccessKey, browserSessionMarker, bearerSession } from "@/lib/auth";
import { isNativeApp, getBackendUrl, setBackendUrl, normalizeBackendUrl, isRustAndroid, verifyAndroidBackend } from "@/lib/backend";
import { chatEngine } from "@/lib/chatTransport";
import { getApiBaseUrl } from "@/lib/config";
import { useI18n } from "@/lib/i18n";

type Phase = "loading" | "ok" | "login" | "neterror" | "server" | "legacy" | "https" | "desktop-expired";

interface AuthStatus {
  local: boolean;
  configured: boolean;
  authenticated: boolean;
  session_id?: string;
}

export default function AuthGate({ children }: { children: ReactNode }) {
  const { t } = useI18n();
  const [phase, setPhase] = useState<Phase>("loading");
  const [key, setKey] = useState("");
  const [server, setServer] = useState("");
  const [error, setError] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [rust, setRust] = useState(false);
  const [desktop, setDesktop] = useState(false);

  const checkStatus = useCallback(async () => {
    discardLegacyAccessKey();
    // Native app with no backend chosen yet: ask for the server first.
    if (isNativeApp() && !getBackendUrl()) {
      setPhase("server");
      return;
    }
    setPhase("loading");
    try {
      if (isRustAndroid()) {
        const abort = new AbortController();
        const timer = window.setTimeout(() => abort.abort(), 10000);
        try { await verifyAndroidBackend(getBackendUrl(), getBackendUrl, abort.signal); }
        finally { window.clearTimeout(timer); }
      }
      const bootstrap = (window as Window & { __winktermDesktopReady?: Promise<unknown> }).__winktermDesktopReady;
      if (bootstrap) { setDesktop(true); await bootstrap; }
      const origin = new URL(getApiBaseUrl() || window.location.origin, window.location.origin).origin;
      const health=await fetch(new URL("/health",origin),{credentials:"omit",redirect:"error",cache:"no-store"});
      if(!health.ok)throw new Error("Backend unavailable");
      const identity=chatEngine(await health.json());
      const engine=identity==="rust";
      setRust(engine);
      const localHttp=(url:URL)=>url.protocol==="http:"&&["127.0.0.1","localhost","[::1]"].includes(url.hostname);
      const target=new URL(origin);
      // Explicitly retire remote access via Python. Its local-peer bypass and
      // query credential transport cannot provide the Rust session boundary.
      if(!engine&&(!localHttp(target)||!localHttp(new URL(window.location.origin))||isNativeApp())){
        clearAccessKey();setPhase("legacy");return;
      }
      if(engine&&target.protocol!=="https:"&&!localHttp(target)){setPhase("https");return;}
      const res = await axios.get<AuthStatus>("/api/auth/status");
      const { local, authenticated } = res.data;
      if ((!engine && !isRustAndroid() && local) || authenticated) {
        if(engine && !getAccessKey() && browserSessionMarker(res.data.session_id))setAccessKey(res.data.session_id);
        if(engine && !getAccessKey())throw new Error("Missing session identity");
        setPhase("ok");
      } else {
        setPhase(!engine?"legacy":bootstrap?"desktop-expired":"login");
      }
    } catch(e:unknown) {
      if((e as {response?:{status?:number}})?.response?.status===401){clearAccessKey();setPhase("login");return;}
      setPhase("neterror");
    }
  }, []);

  useEffect(() => {
    checkStatus();
  }, [checkStatus]);

  const handleSaveServer = () => {
    setError("");
    try {
      const next = normalizeBackendUrl(server, isRustAndroid());
      // Never forward the previous backend's stored credential to a new
      // server. Re-enter the key even when selecting the same server.
      clearAccessKey();
      setBackendUrl(next);
    } catch {
      setError(t(isRustAndroid() ? "auth.errHttpsUrl" : "auth.errBadUrl"));
      return;
    }
    // Reload so axios baseURL / WS clients re-init against the new backend.
    window.location.reload();
  };

  const handleSubmit = async () => {
    setError("");
    const trimmed = key.trim();
    if(submitting||!rust||phase!=="login")return;
    if (!trimmed) {
      setError(t("auth.errWrongKey"));
      return;
    }

    setSubmitting(true);
    try {
      const endpoint = "/api/auth/login";
      if (isRustAndroid()) {
        const abort = new AbortController();
        const timer = window.setTimeout(() => abort.abort(), 10000);
        try { await verifyAndroidBackend(getBackendUrl(), getBackendUrl, abort.signal); }
        finally { window.clearTimeout(timer); }
      }
      const origin=new URL(getApiBaseUrl()||window.location.origin,window.location.origin).origin;
      const sameOrigin=origin===window.location.origin;
      const result=await axios.post(endpoint,{key:trimmed},{
        adapter:"fetch",fetchOptions:{redirect:"error",cache:"no-store"},
        headers:{"X-Winkterm-Session":sameOrigin?"browser":"bearer"}
      });
      const session=sameOrigin?result.data?.session_id:result.data?.session_token;
      if(!(sameOrigin?browserSessionMarker(session):bearerSession(session)))throw new Error("Invalid session response");
      setAccessKey(session);
      setKey("");setSubmitting(false);
      await checkStatus();
    } catch (e: unknown) {
      const err = e as { response?: { status?: number; data?: { detail?: string } } };
      setError(t(err.response?.status===401?"auth.errWrongKey":"auth.errNetwork"));
      setSubmitting(false);
    }
  };

  useEffect(()=>{
    if(phase!=="ok"||!rust)return;
    let closed=false;
    const verify=async()=>{
      const captured=getAccessKey();
      try{
        const res=await axios.get<AuthStatus>("/api/auth/status",{timeout:5000});
        if(!closed&&captured===getAccessKey()&&!res.data.authenticated){clearAccessKey();setPhase(desktop?"desktop-expired":"login");}
      }catch(e:unknown){
        if(!closed&&captured===getAccessKey()&&(e as {response?:{status?:number}})?.response?.status===401){
          clearAccessKey();setPhase(desktop?"desktop-expired":"login");
        }
      }
    };
    const timer=window.setInterval(()=>void verify(),15000);
    window.addEventListener("focus",verify);
    return ()=>{closed=true;window.clearInterval(timer);window.removeEventListener("focus",verify)};
  },[phase,rust,desktop]);
  const logout=async()=>{
    setError("");
    try{
      if(rust)await axios.post("/api/auth/logout",{});
      clearAccessKey();setKey("");setPhase("login");
    }catch{setError(t("auth.errNetwork"));}
  };
  if (phase === "ok") return <>{children}{!desktop&&getAccessKey()&&
    <div data-winkterm-floating-session-control style={{position:"fixed",right:12,bottom:12,zIndex:100,display:"flex",alignItems:"center",gap:6}}>
      {error&&<span role="status" style={errorStyle}>{error}</span>}
      <button type="button" style={{...btnStyle,fontSize:11,padding:"5px 10px"}} onClick={()=>void logout()}>
        {t("auth.logout")}
      </button>
    </div>}</>;
  if (phase === "loading") {
    return <div style={overlayStyle} aria-busy="true" />;
  }

  if (phase === "server") {
    return (
      <Overlay>
        <div style={titleStyle}>{t("auth.serverTitle")}</div>
        <div style={descStyle}>{t(isRustAndroid() ? "auth.rustAndroidServerDesc" : "auth.serverDesc")}</div>
        <label style={labelStyle}>{t("auth.serverLabel")}</label>
        <input
          type="url"
          inputMode="url"
          autoFocus
          style={inputStyle}
          value={server}
          placeholder={t("auth.serverPlaceholder")}
          onChange={(e) => setServer(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") handleSaveServer();
          }}
        />
        {error && <div style={errorStyle}>{error}</div>}
        <button style={btnStyle} onClick={handleSaveServer}>
          {t("auth.submitServer")}
        </button>
      </Overlay>
    );
  }

  if (phase === "neterror") {
    return (
      <Overlay>
        <div style={titleStyle}>{t(isRustAndroid() ? "auth.rustAndroidNetworkError" : "auth.errNetwork")}</div>
        <button style={btnStyle} onClick={checkStatus}>
          {t("auth.retry")}
        </button>
        {isNativeApp() && (
          <button style={linkBtnStyle} onClick={() => setPhase("server")}>
            {t("auth.changeServer")}
          </button>
        )}
      </Overlay>
    );
  }

  if(phase==="legacy"||phase==="https"||phase==="desktop-expired")return <Overlay>
    <div style={titleStyle}>{t(phase==="legacy"?"auth.legacyUnsupported":phase==="https"?"auth.httpsRequired":"auth.sessionExpired")}</div>
    {phase==="desktop-expired"?<button style={btnStyle} onClick={()=>window.location.reload()}>{t("auth.retry")}</button>:
      isNativeApp()?<button style={btnStyle} onClick={()=>setPhase("server")}>{t("auth.changeServer")}</button>:null}
  </Overlay>;

  return (
    <Overlay>
      <div style={titleStyle}>{t("auth.loginTitle")}</div>
      <div style={descStyle}>{t("auth.loginDesc")}</div>

      <label style={labelStyle}>{t("auth.keyLabel")}</label>
      <input
        type="password"
        autoFocus
        style={inputStyle}
        value={key}
        placeholder={t("auth.keyPlaceholder")}
        onChange={(e) => setKey(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") handleSubmit();
        }}
      />

      {error && <div style={errorStyle}>{error}</div>}

      <button style={btnStyle} onClick={handleSubmit} disabled={submitting}>
        {submitting ? "..." : t("auth.submitLogin")}
      </button>

      {isNativeApp() && (
        <button style={linkBtnStyle} onClick={() => setPhase("server")}>
          {t("auth.changeServer")}
        </button>
      )}
    </Overlay>
  );
}

function Overlay({ children }: { children: ReactNode }) {
  return (
    <div style={overlayStyle}>
      <div style={cardStyle}>{children}</div>
    </div>
  );
}

const overlayStyle: React.CSSProperties = {
  position: "fixed",
  inset: 0,
  background: "var(--bg-primary)",
  display: "flex",
  alignItems: "center",
  justifyContent: "center",
  zIndex: 9999,
};

const cardStyle: React.CSSProperties = {
  width: 360,
  maxWidth: "90vw",
  background: "var(--bg-secondary)",
  border: "1px solid var(--border-default)",
  borderRadius: 10,
  padding: "28px 28px 24px",
  display: "flex",
  flexDirection: "column",
  boxShadow: "var(--shadow-lg)",
};

const titleStyle: React.CSSProperties = {
  fontSize: 18,
  fontWeight: 600,
  color: "var(--fg-primary)",
  marginBottom: 8,
};

const descStyle: React.CSSProperties = {
  fontSize: 13,
  color: "var(--fg-secondary)",
  marginBottom: 20,
  lineHeight: 1.5,
};

const labelStyle: React.CSSProperties = {
  fontSize: 12,
  color: "var(--fg-secondary)",
  marginBottom: 6,
};

const inputStyle: React.CSSProperties = {
  background: "var(--bg-primary)",
  border: "1px solid var(--border-default)",
  borderRadius: 6,
  color: "var(--fg-primary)",
  fontSize: 14,
  padding: "9px 12px",
  marginBottom: 14,
  outline: "none",
};

const errorStyle: React.CSSProperties = {
  fontSize: 12,
  color: "var(--error)",
  marginBottom: 12,
};

const btnStyle: React.CSSProperties = {
  background: "var(--accent-primary)",
  border: "none",
  borderRadius: 6,
  color: "#ffffff",
  fontSize: 14,
  fontWeight: 500,
  padding: "10px 16px",
  cursor: "pointer",
  marginTop: 4,
};

const linkBtnStyle: React.CSSProperties = {
  background: "transparent",
  border: "none",
  color: "var(--fg-secondary)",
  fontSize: 12,
  padding: "10px 0 0",
  cursor: "pointer",
  textDecoration: "underline",
};
