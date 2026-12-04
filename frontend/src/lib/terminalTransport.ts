export type TerminalBackend = { engine: "rust" | "python"; origin: string };

export function matchedSocketBase(origin: string, wsBase: string, path: "/ws/terminal" | "/ws/chat" | "/ws/vnc"): URL {
  const http = new URL(origin);
  const ws = new URL(wsBase);
  if (!["http:", "https:"].includes(http.protocol) || http.username || http.password ||
      http.pathname !== "/" || http.search || http.hash ||
      ws.protocol !== (http.protocol === "https:" ? "wss:" : "ws:") ||
      ws.host !== http.host || ws.pathname !== path ||
      ws.username || ws.password || ws.search || ws.hash ||
      wsBase.includes("\\") || wsBase.includes("?") || wsBase.includes("#")) {
    throw new Error("Terminal backend origin mismatch");
  }
  return ws;
}

export function terminalSocketBase(origin: string, wsBase: string): URL {
  return matchedSocketBase(origin, wsBase, "/ws/terminal");
}

export function legacyChatSocketUrl(backend: TerminalBackend, terminalBase: string, key: string): string {
  if (backend.engine !== "python") throw new Error("Legacy chat unavailable");
  const url = terminalSocketBase(backend.origin, terminalBase);
  url.pathname = "/ws/chat";
  if (key) url.searchParams.set("key", key);
  return url.href;
}

export function legacyVncSocketUrl(backend: TerminalBackend, base: string, sessionId: string,
  connectionId: string, port: number, key: string): string {
  if (backend.engine !== "python" || !/^[A-Za-z0-9_-]{1,80}$/.test(sessionId) ||
      !connectionId || !Number.isInteger(port) || port < 1 || port > 65535) throw new Error("Invalid legacy VNC scope");
  const url = matchedSocketBase(backend.origin, base, "/ws/vnc");
  url.pathname += "/" + sessionId;
  url.searchParams.set("connection_id", connectionId);
  url.searchParams.set("port", String(port));
  if (key) url.searchParams.set("key", key);
  return url.href;
}

export function terminalSocketUrl(backend: TerminalBackend, wsBase: string,
  sessionId: string, kind: "local" | "ssh", connectionId: string | undefined,
  key: string, ticket?: unknown): string {
  if (!/^[A-Za-z0-9_-]{1,80}$/.test(sessionId)) throw new Error("Invalid terminal session");
  const url = terminalSocketBase(backend.origin, wsBase);
  url.pathname += "/" + sessionId;
  if (kind === "ssh") {
    if (!connectionId) throw new Error("Missing SSH connection");
    url.searchParams.set("type", "ssh");
    url.searchParams.set("connection_id", connectionId);
  }
  if (backend.engine === "rust") {
    if (typeof ticket !== "string" ||
        !/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(ticket)) {
      throw new Error("Missing or invalid terminal ticket");
    }
    url.searchParams.set("ticket", ticket);
  } else if (backend.engine === "python") {
    if (ticket !== undefined) throw new Error("Unexpected legacy terminal ticket");
    if (key) url.searchParams.set("key", key);
  } else {
    throw new Error("Unrecognized terminal backend");
  }
  return url.href;
}

export function terminalLink(uri: string): string {
  const url = new URL(uri);
  if (!["http:", "https:"].includes(url.protocol) || url.username || url.password) {
    throw new Error("Unsupported terminal link");
  }
  return url.href;
}
