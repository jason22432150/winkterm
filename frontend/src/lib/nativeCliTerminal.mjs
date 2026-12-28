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

// Display only. These strings must never be passed to a terminal input API.
// Validate components before quoting: CMD expands %VAR% even inside quotes.
function drivePath(value) {
  if (typeof value !== "string" || value.length > 4096) return "";
  const path=value.replace(/^\\\\\?\\(?=[A-Za-z]:\\)/,"");
  if (!/^[A-Za-z]:\\/.test(path)) return "";
  const parts=path.slice(3).split("\\");
  if (!parts.every(p=>p && /^[\p{L}\p{M}\p{N}_ .@()'-]+$/u.test(p) && !/[. ]$/.test(p) &&
      !/^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\.|$)/i.test(p))) return "";
  return path;
}
const detectedWindowsCodex=/\\AppData\\Local\\Programs\\OpenAI\\Codex\\bin\\codex\.exe$/i;
export function nativeLaunchHint(row,project=row?.native_project??"") {
  const candidates=Array.isArray(row?.candidates)?row.candidates.map(drivePath).filter(Boolean):[];
  if (row?.provider==="cursor" && row.native_terminal_available===true) {
    const profile=row.native_cursor_profile;
    const home=drivePath(profile?.home),local=drivePath(profile?.local_app_data),roaming=drivePath(profile?.app_data);
    const path=candidates.find(p=>local && (p.toLowerCase()===(local+"\\cursor-agent\\agent.cmd").toLowerCase() ||
      p.toLowerCase()===(local+"\\cursor-agent\\cursor-agent.cmd").toLowerCase()));
    // Run the installer's .cmd with its desktop profile only in a child CMD.
    // No service setting, parent shell environment, login file or cookie is changed.
    const command=home && local && roaming && path
      ? '"%ComSpec%" /d /v:off /s /c "set "HOME='+home+'" && set "USERPROFILE='+home+
        '" && set "APPDATA='+roaming+'" && set "LOCALAPPDATA='+local+'" && "'+path+'""'
      : "";
    return {shell:"CMD",command:command.length<=8191?command:""};
  }
  const args=" --sandbox read-only --ask-for-approval on-request";
  const path=row?.available===true && typeof row.path==="string"?row.path:"";
  const verified=drivePath(path);
  const winExe=/\\codex(?:-(?:x86_64|aarch64)-pc-windows-msvc)?\.exe$/i.test(verified)?verified:
    candidates.find(p=>detectedWindowsCodex.test(p));
  if (winExe || row?.native_codex_home!=null || row?.native_windows===true) {
    const home=drivePath(row.native_codex_home),work=drivePath(project);
    const command=winExe && /\\\.codex$/i.test(home) && work
      ? 'set "CODEX_HOME='+home+'" && "'+winExe+'"'+args+' -C "'+work+'"'
      : "";
    return {shell:"CMD",command:command.length<=8191?command:""};
  }
  if (/^\/(?:[\p{L}\p{M}\p{N}_ .@()'-]+\/)*codex$/u.test(path))
    return {shell:"POSIX",command:"'"+path.replaceAll("'","'\\''")+"'"+args};
  return {shell:"PATH",command:"codex"+args};
}
