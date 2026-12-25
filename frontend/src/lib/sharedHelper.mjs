// User-launched POSIX foreground helper. Never execute or paste automatically.
// The short-lived one-time token is entered separately, never in argv/history.
const SCRIPT = String.raw`import base64, datetime, http.client, json, os, re, select, signal, sys, termios, time
port, ident, nonce = sys.argv[1:]
if not (re.fullmatch(r'[1-9][0-9]{0,4}', port) and 1 <= int(port) <= 65535 and re.fullmatch(r'[0-9a-f]{32}', ident) and re.fullmatch(r'[0-9a-f]{32}', nonce)):
    sys.exit(1)
if not (os.isatty(0) and os.isatty(1) and os.ttyname(0) == os.ttyname(1) and os.tcgetpgrp(0) == os.getpgrp()):
    sys.exit("WinkTerm: use the selected foreground POSIX terminal.")
fd = 0
deadline = time.monotonic() + 120
original = termios.tcgetattr(fd)
class Revoked(Exception):
    pass
def stop(*_):
    raise Revoked()
def guard(wait=0):
    if time.monotonic() >= deadline or os.tcgetpgrp(fd) != os.getpgrp():
        raise Revoked()
    if select.select([fd], [], [], wait)[0]:
        raise Revoked()
def marker(kind, data=""):
    sys.stdout.write("\x1b]777;winkterm-shared;" + kind + ";" + nonce + data + "\x07")
    sys.stdout.flush()
def hidden_token():
    print("WinkTerm one-time token (hidden): ", end="", flush=True)
    token = b""
    while True:
        if time.monotonic() >= deadline or os.tcgetpgrp(fd) != os.getpgrp():
            raise Revoked()
        if not select.select([fd], [], [], .1)[0]:
            continue
        byte = os.read(fd, 1)
        if byte in (b"\r", b"\n") and len(token) == 64:
            print(flush=True)
            return token.decode("ascii")
        if not byte or not re.fullmatch(b"[0-9a-f]", byte) or len(token) >= 64:
            raise Revoked()
        token += byte
def take(token):
    conn = http.client.HTTPConnection("127.0.0.1", int(port), timeout=.8)
    try:
        conn.request("POST", "/api/shared-pty/" + ident + "/take", body=json.dumps({"token": token}), headers={"Content-Type":"application/json"})
        response = conn.getresponse()
        if response.status != 200:
            raise Revoked()
        data = response.read(1025)
        if len(data) > 1024:
            raise Revoked()
        value = json.loads(data)
        if type(value) is not dict or set(value) != {"actions"}:
            raise Revoked()
        actions = value["actions"]
        if (type(actions) is not list or len(actions) > 3 or any(type(a) is not str or a not in ("cwd", "system", "utc") for a in actions) or len(set(actions)) != len(actions)):
            raise Revoked()
        return actions
    finally:
        conn.close()
def safe_field(text):
    text = "".join(c if c.isprintable() else "\\u%04x" % ord(c) for c in str(text))
    data = text.encode("utf-8")
    return data[:765].decode("utf-8", "ignore") + "..." if len(data) > 768 else text
def diagnose(action):
    # Fixed direct OS queries. There is no eval, arbitrary subprocess or shell.
    if action == "cwd":
        return "pwd (physical)", safe_field(os.getcwd())
    if action == "system":
        u = os.uname()
        return "uname -srm", safe_field(u.sysname + " " + u.release + " " + u.machine)
    if action == "utc":
        return "date -u", datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")
    raise Revoked()
started = False
sigs = (signal.SIGINT, signal.SIGTERM, signal.SIGHUP, signal.SIGTSTP, signal.SIGCONT, signal.SIGALRM)
try:
    for sig in sigs:
        signal.signal(sig, stop)
    signal.setitimer(signal.ITIMER_REAL, 120)
    guard()
    mode = termios.tcgetattr(fd)
    mode[0] &= ~termios.IXON
    mode[3] &= ~(termios.ICANON | termios.ECHO | termios.ECHONL | termios.IEXTEN)
    mode[3] |= termios.ISIG
    mode[6][termios.VMIN] = 1
    mode[6][termios.VTIME] = 0
    started = True
    termios.tcsetattr(fd, termios.TCSANOW, mode)
    token = hidden_token()
    guard()
    if take(token):
        raise Revoked()
    guard()
    marker("ready")
    print("[WinkTerm] Ready for one approved read-only batch. Any key cancels.", flush=True)
    while True:
        guard(1.0)
        guard()
        actions = take(token)
        guard()
        if not actions:
            continue
        lines = []
        for action in actions:
            guard()
            label, value = diagnose(action)
            guard()
            line = "$ " + label + "\n" + value
            print(line, flush=True)
            lines.append(line)
        result = "\n".join(lines).encode("utf-8")
        guard()
        if len(result) > 4096:
            raise Revoked()
        marker("result", ";" + base64.b64encode(result).decode("ascii"))
        break
except (Revoked, OSError, ValueError, http.client.HTTPException):
    pass
finally:
    # Ensure repeated cancellation cannot interrupt restoration. Never restore
    # terminal modes or emit output into a different foreground process group.
    for sig in sigs:
        signal.signal(sig, signal.SIG_IGN)
    signal.setitimer(signal.ITIMER_REAL, 0)
    if started and os.tcgetpgrp(fd) == os.getpgrp():
        termios.tcsetattr(fd, termios.TCSAFLUSH, original)
        marker("done")
        print("[WinkTerm] Shared helper stopped. Terminal returned.", flush=True)
`;
const quote = text => "'" + text.replace(/'/g, "'\\''") + "'";
export function helperCommand(base, id, token, nonce) {
  const match = typeof base === "string" && /^http:\/\/127\.0\.0\.1:([1-9][0-9]{0,4})$/.exec(base);
  if (!match || Number(match[1]) > 65535 || typeof id !== "string" || !/^[0-9a-f]{32}$/.test(id) || typeof token !== "string" || !/^[0-9a-f]{64}$/.test(token) || typeof nonce !== "string" || !/^[0-9a-f]{32}$/.test(nonce)) throw new Error("Invalid shared helper scope");
  return "python3 -I -S -B -c " + quote(SCRIPT) + " " + [match[1], id, nonce].map(quote).join(" ");
}
