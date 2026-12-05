// Fail closed on an unknown backend. Rust uses only a scoped ticket.
export type ChatEngine = "unknown" | "rust" | "python";

export function chatEngine(health: unknown): Exclude<ChatEngine, "unknown"> {
  if (!health || typeof health !== "object") throw new Error("Unknown chat backend");
  const data = health as { status?: unknown; engine?: unknown; version?: unknown };
  if (data.status !== "ok") throw new Error("Unknown chat backend");
  if (data.engine === "rust") return "rust";
  if (data.engine === undefined && typeof data.version === "string") return "python";
  throw new Error("Unknown chat backend");
}

export function chatApiOrigin(pageHref: string, configured: string, actual: string): string {
  const parse = (base: string) => {
    const url = new URL(base || new URL(pageHref).origin, pageHref);
    if (!["http:", "https:"].includes(url.protocol) || url.username || url.password ||
        url.pathname !== "/" || url.search || url.hash || base.includes("\\") ||
        base.includes("?") || base.includes("#")) throw new Error("Invalid chat API origin");
    return url.origin;
  };
  const origin = parse(configured);
  if (origin !== parse(actual)) throw new Error("Backend changed; reload required");
  return origin;
}

export function rustChatUrl(origin: string, ticket: unknown): string {
  if (typeof ticket !== "string" ||
      !/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i.test(ticket)) {
    throw new Error("Invalid chat ticket");
  }
  const url = new URL("/ws/chat", origin);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  url.searchParams.set("ticket", ticket);
  return url.toString();
}

export function newChatId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}
