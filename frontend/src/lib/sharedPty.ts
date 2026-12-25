type FixedAction =
  | "cwd"
  | "system"
  | "utc"
  | "docker_ps"
  | "docker_ps_all"
  | "docker_stats"
  | "list_here";
export type Action =
  | FixedAction
  | `mkdir:${string}`
  | `list_dir:${string}`
  | `docker_logs:${string}`;

const basic = new Set<Action>(["cwd", "system", "utc"]);
const restricted = new Set<Action>([
  "docker_ps",
  "docker_ps_all",
  "docker_stats",
  "list_here",
]);
const fixedCommands: Record<FixedAction, string> = {
  cwd: "pwd (physical)",
  system: "uname -srm",
  utc: "date -u",
  docker_ps: "docker --host unix:///var/run/docker.sock ps",
  docker_ps_all: "docker --host unix:///var/run/docker.sock ps -a",
  docker_stats: "docker --host unix:///var/run/docker.sock stats --no-stream",
  list_here: "/bin/ls -la .",
};
const child = /^[A-Za-z0-9][A-Za-z0-9._-]{0,47}$/;
const container = /^[0-9a-f]{12,64}$/;
function explicitAllowed(a: Action): boolean {
  if (restricted.has(a)) return true;
  const [kind, value, ...extra] = a.split(":");
  return (
    !extra.length &&
    typeof value === "string" &&
    (((kind === "mkdir" || kind === "list_dir") && child.test(value)) ||
      (kind === "docker_logs" && container.test(value)))
  );
}
export function actionCommand(a: Action): string {
  if (Object.prototype.hasOwnProperty.call(fixedCommands, a))
    return fixedCommands[a as FixedAction];
  if (!explicitAllowed(a)) return "";
  const [kind, value] = a.split(":");
  return kind === "mkdir"
    ? "mkdir " + value
    : kind === "list_dir"
    ? "/bin/ls -la ./" + value
    : "docker --host unix:///var/run/docker.sock logs --tail 30 " + value;
}
export function automaticAllowed(a: Action[]): boolean {
  return (
    a.length > 0 &&
    a.length <= 3 &&
    new Set(a).size === a.length &&
    a.every((x) => basic.has(x))
  );
}
export function plan(raw: string): Action[] | null {
  if (raw.length > 180) return null;
  try {
    const p = JSON.parse(raw);
    if (
      !p ||
      Object.keys(p).join() !== "actions" ||
      !Array.isArray(p.actions) ||
      !p.actions.every((x: unknown) => typeof x === "string")
    )
      return null;
    return automaticAllowed(p.actions) ||
      (p.actions.length === 1 && explicitAllowed(p.actions[0]))
      ? p.actions
      : null;
  } catch {
    return null;
  }
}
export function clip(s: string) {
  if (s.length > 32768) return "";
  s = s
    .replace(/\x1b\][^\x07\x1b]*(?:\x07|\x1b\\|$)/g, "")
    .replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/[\x00-\x09\x0b-\x1f\x7f-\x9f\u202a-\u202e\u2066-\u2069]/g, "")
    .replace(
      /-----BEGIN [^-\n]{0,48}PRIVATE KEY-----[\s\S]*?(?:-----END [^-\n]{0,48}PRIVATE KEY-----|$)/gi,
      "[REDACTED]"
    )
    .replace(
      /[^\n]*(?:authorization\s*:|cookie\s*:|api[-_]?key\s*[:=]|password\s*[:=]|token\s*[:=]|secret\s*[:=])[^\n]*/gi,
      "[REDACTED]"
    )
    .replace(
      /\b(?:sk-[\w-]{12,}|gh[pousr]_[\w]{16,}|[a-f0-9]{64})\b/gi,
      "[REDACTED]"
    );
  let out = "",
    n = 0;
  const enc = new TextEncoder();
  for (const c of s) {
    n += enc.encode(c).length;
    if (n > 2048) break;
    out += c;
  }
  return out.trim();
}
type Port = {
  available: () => boolean;
  capture: () => () => boolean;
  selection: () => string;
};
type Event = { key: string; kind: "change" | "user" | "frame"; data?: string };
const ports = new Map<string, Port>(),
  listeners = new Set<(e: Event) => void>();
export function watch(f: (e: Event) => void) {
  listeners.add(f);
  return () => {
    listeners.delete(f);
  };
}
function fire(e: Event) {
  for (const f of listeners) f(e);
}
export function register(key: string, port: Port) {
  ports.set(key, port);
  fire({ key, kind: "change" });
  const send = (kind: Event["kind"], data?: string) => {
    if (ports.get(key) === port) fire({ key, kind, data });
  };
  return {
    user: () => send("user"),
    change: () => send("change"),
    frame: (s: string) => send("frame", s),
    close: () => {
      if (ports.get(key) === port) {
        ports.delete(key);
        fire({ key, kind: "change" });
      }
    },
  };
}
export function bind(key: string) {
  const p = ports.get(key);
  if (!p?.available()) return null;
  const valid = p.capture(),
    live = () => ports.get(key) === p && p.available() && valid();
  return live()
    ? { live, selection: () => (live() ? clip(p.selection()) : "") }
    : null;
}
export function frame(s: string, nonce: string) {
  if (!/^[a-f0-9]{32}$/.test(nonce) || s.length > 5600) return null;
  const [prefix, k, n, ...r] = s.split(";");
  if (prefix !== "winkterm-shared" || n !== nonce) return null;
  if (!r.length && (k === "prompt" || k === "ready" || k === "done"))
    return { kind: k, text: "" };
  if (
    k !== "result" ||
    r.length !== 1 ||
    !r[0] ||
    !/^[A-Za-z0-9+/]+={0,2}$/.test(r[0])
  )
    return null;
  try {
    const b = Uint8Array.from(atob(r[0]), (c) => c.charCodeAt(0));
    if (b.length > 4096) return null;
    return {
      kind: k,
      text: clip(new TextDecoder("utf-8", { fatal: true }).decode(b)),
    };
  } catch {
    return null;
  }
}
