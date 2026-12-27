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
