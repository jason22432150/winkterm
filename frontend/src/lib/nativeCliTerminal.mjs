// Presentation only. No input, screen capture, account access, or process-launch API.
export function createRegistry() {
  const records = new Map(), listeners = new Set();
  let version = 0, lease = null;
  function notify() { version++; for (const f of listeners) f(); }
  function release(expected) {
    if (!expected || lease !== expected) return;
    lease = null;
    try { expected.restore(); } finally { try { expected.closed(); } finally { notify(); } }
  }
  return {
    subscribe(f) { listeners.add(f); return () => listeners.delete(f); },
    snapshot: () => version,
    available(key) { return !!records.get(key)?.ready(); },
    register(key, impl) {
      const port = { ...impl }; // unique even when the caller reuses a port object
      if (lease?.key === key) release(lease);
      records.set(key, port); notify();
      return {
        changed() {
          if (records.get(key) !== port) return;
          if (lease?.port === port && (!lease.current() || !port.ready())) release(lease);
          else notify();
        },
        close() {
          if (records.get(key) !== port) return;
          records.delete(key);
          if (lease?.port === port) release(lease); else notify();
        }
      };
    },
    open(key, host, closed) {
      const port = records.get(key);
      if (!port || lease || !port.ready()) return null;
      const current = port.capture();
      if (!current()) return null;
      const restore = port.mount(host);
      if (typeof restore !== "function") return null;
      const own = {key, port, current, restore, closed}; lease = own; notify();
      return () => release(own);
    }
  };
}
export const nativeCliTerminal = createRegistry();

// Display-only: never send this string to a PTY. Strict character lists also
// exclude smart quotes interpreted as delimiters by PowerShell and bidi controls.
export function nativeLaunchHint(row) {
  if(row?.provider==="cursor"&&row.native_terminal_available===true){
    const candidates=Array.isArray(row.candidates)?row.candidates:[];
    const path=candidates.find(p=>typeof p==="string"&&/^[A-Za-z]:\\(?:[\p{L}\p{M}\p{N}_ .@()'-]+\\)+AppData\\Local\\cursor-agent\\(?:agent|cursor-agent)\.cmd$/iu.test(p));
    if(path)return {shell:"PowerShell",command:"& '"+path.replaceAll("'","''")+"'"};
    return {shell:"PATH",command:"agent"};
  }
  const args=" --sandbox read-only --ask-for-approval untrusted";
  const path=row?.available===true&&typeof row.path==="string"?row.path:"";
  if (/^[A-Za-z]:\\(?:[\p{L}\p{M}\p{N}_ .@()'-]+\\)*codex\.exe$/iu.test(path))
    return {shell:"PowerShell",command:"& '"+path.replaceAll("'","''")+"'"+args};
  if (/^\/(?:[\p{L}\p{M}\p{N}_ .@()'-]+\/)*codex$/u.test(path))
    return {shell:"POSIX",command:"'"+path.replaceAll("'","'\\''")+"'"+args};
  return {shell:"PATH",command:"codex"+args};
}
