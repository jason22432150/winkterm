export type TerminalBackend = { engine: "rust" | "python"; origin: string };

export function terminalSocketBase(origin: string, wsBase: string): URL {
  const http = new URL(origin);
  const ws = new URL(wsBase);
  if (!["http:", "https:"].includes(http.protocol) || http.username || http.password ||
      http.pathname !== "/" || http.search || http.hash ||
      ws.protocol !== (http.protocol === "https:" ? "wss:" : "ws:") ||
      ws.host !== http.host || ws.pathname !== "/ws/terminal" ||
      ws.username || ws.password || ws.search || ws.hash ||
      wsBase.includes("\\") || wsBase.includes("?") || wsBase.includes("#")) {
    throw new Error("Terminal backend origin mismatch");
  }
  return ws;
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
