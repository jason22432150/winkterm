// Shared request boundary for the experimental Rust SSH/SFTP panel.
type InlineFields = {
  authType: "password" | "key";
  password: string;
  privateKey: string;
  passphrase: string;
};
type Target = { host: string; port: number; trust: "unknown" | "trusted" | "changed" };
type Saved = { id: string; host: string; port: number; username: string };

export function inlineSshAuth(fields: InlineFields) {
  if (fields.authType === "password") {
    return fields.password ? { auth_type: "password" as const, password: fields.password } : null;
  }
  return fields.privateKey ? {
    auth_type: "key" as const, private_key: fields.privateKey,
    ...(fields.passphrase ? { passphrase: fields.passphrase } : {}),
  } : null;
}

export function buildSshAuth(
  observed: Target | null,
  username: string,
  credentialId: string,
  saved: Saved | undefined,
  fields: InlineFields,
) {
  if (observed?.trust !== "trusted" || !username.trim()) return null;
  if (credentialId) {
    if (!saved || saved.id !== credentialId ||
      saved.host !== observed.host.toLowerCase() ||
      saved.port !== observed.port || saved.username !== username) return null;
    // A missing or mismatched reference must never fall back to raw secrets.
    return { credential_id: credentialId };
  }
  return inlineSshAuth(fields);
}

const loopback = (hostname: string) => ["localhost", "127.0.0.1", "[::1]"].includes(hostname);

export function assertSafeTransport(pageHref: string, configuredBase: string, actualBase?: string) {
  const page = new URL(pageHref);
  const configured = new URL(configuredBase || page.origin, page);
  const actual = new URL(actualBase || page.origin, page);
  if (configured.href !== actual.href) throw new Error("SSH API base URL changed; reload required");
  if (actual.username || actual.password ||
      !(actual.protocol === "https:" || (actual.protocol === "http:" && loopback(actual.hostname))) ||
      (page.protocol === "http:" && !loopback(page.hostname))) {
    throw new Error("SSH credentials require HTTPS or local HTTP development");
  }
}

// Preserve the user's editable string (including an empty field) until a
// request is made. Never coerce an empty field to port zero.
export function parseSshPort(value: string): number | null {
  if (!/^\d+$/.test(value)) return null;
  const port = Number(value);
  return Number.isInteger(port) && port >= 1 && port <= 65535 ? port : null;
}
