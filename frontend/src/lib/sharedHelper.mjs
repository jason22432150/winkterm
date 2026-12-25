// User-launched POSIX foreground helper. Never execute or paste automatically.
// The short-lived one-time token is entered separately, never in argv/history.
const SCRIPT = String.raw`import base64, datetime, http.client, json, os, re, select, signal, stat, subprocess, sys, termios, time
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
BASIC = ("cwd", "system", "utc")
def allowed(a):
    return (type(a) is str and (a in BASIC or a in ("docker_ps","docker_ps_all","docker_stats","list_here") or re.fullmatch(r"(mkdir|list_dir):[A-Za-z0-9][A-Za-z0-9._-]{0,47}",a) or re.fullmatch(r"docker_logs:[0-9a-f]{12,64}",a)))
def request(kind, token):
    conn = http.client.HTTPConnection("127.0.0.1", int(port), timeout=.8)
    try:
        conn.request("POST", "/api/shared-pty/" + ident + "/" + kind, body=json.dumps({"token": token}), headers={"Content-Type":"application/json"})
        response = conn.getresponse()
        if response.status != 200:
            raise Revoked()
        data = response.read(1025)
        if len(data) > 1024:
            raise Revoked()
        value = json.loads(data)
        return value
    finally:
        conn.close()
def check(token):
    if request("check", token) != {"active": True}:
        raise Revoked()
def take(token):
        value = request("take", token)
        if type(value) is not dict or set(value) != {"actions"}:
            raise Revoked()
        actions = value["actions"]
        if (type(actions) is not list or len(actions) > 3 or any(not allowed(a) for a in actions) or len(set(actions)) != len(actions) or (len(actions) > 1 and any(a not in BASIC for a in actions))):
            raise Revoked()
        return actions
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

def trusted_exe(paths):
    # The executable and its canonical path ancestors must be owned by root,
    # with no group/other write. Never consult a cwd or caller PATH.
    for path in paths:
        try:
            physical = os.path.realpath(path)
            item = physical
            while True:
                meta = os.stat(item)
                if meta.st_uid != 0 or meta.st_mode & 0o022:
                    raise OSError()
                if item == physical and not (stat.S_ISREG(meta.st_mode) and meta.st_mode & 0o111):
                    raise OSError()
                parent = os.path.dirname(item)
                if parent == item:
                    return physical
                item = parent
        except OSError:
            continue
    raise Revoked()
def argv_for(action):
    # Parameters are exact single components; they never become shell text.
    if action == "list_here":
        return [trusted_exe(("/bin/ls","/usr/bin/ls")), "-la", "."]
    if action.startswith("list_dir:"):
        path = "./" + action.split(":",1)[1]
        if not stat.S_ISDIR(os.lstat(path).st_mode):
            raise Revoked()
        return [trusted_exe(("/bin/ls","/usr/bin/ls")), "-la", path]
    if not stat.S_ISSOCK(os.stat("/var/run/docker.sock").st_mode):
        raise Revoked()
    path = trusted_exe(("/usr/bin/docker","/Applications/Docker.app/Contents/Resources/bin/docker","/usr/local/bin/docker"))
    args = {"docker_ps":["ps"],"docker_ps_all":["ps","-a"],"docker_stats":["stats","--no-stream"]}
    cmd = ["logs","--tail","30",action.split(":",1)[1]] if action.startswith("docker_logs:") else args[action]
    return [path,"--host","unix:///var/run/docker.sock"] + cmd
def mkdir_builtin(action, token):
    name = action.split(":",1)[1]
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._-]{0,47}", name) or os.mkdir not in os.supports_dir_fd:
        raise Revoked()
    directory = os.open(".", os.O_RDONLY | os.O_DIRECTORY | os.O_CLOEXEC)
    try:
        label = "WinkTerm builtin: mkdir " + name
        print("[WinkTerm] Running approved action: " + label, flush=True)
        check(token)
        guard()
        try:
            # Only the named child of the inherited directory; no overwrite,
            # no create-parents, no symlink traversal and no privilege change.
            os.mkdir(name, dir_fd=directory)
            value="Created directory: " + name + "\n[exit 0]"
        except FileExistsError:
            value="Directory entry already exists; left untouched.\n[exit 1]"
        except OSError:
            value="Could not create directory.\n[exit 1]"
        return label,value
    finally:
        os.close(directory)
def explicit(action, token):
    if action.startswith("mkdir:"):
        return mkdir_builtin(action,token)
    # Fresh mailbox liveness check before dispatch. Commands already completed
    # cannot be undone by revocation, especially mkdir. No password/TTY stdin.
    argv = argv_for(action)
    env = {"PATH":"/usr/bin:/bin","LANG":"C","LC_ALL":"C","HOME":"/var/empty","DOCKER_CONFIG":"/var/empty/winkterm-no-config"}
    if os.path.lexists(env["DOCKER_CONFIG"]):
        raise Revoked()
    check(token)
    guard()
    label = " ".join(argv)
    print("[WinkTerm] Running approved command: " + label, flush=True)
    proc = None
    data = bytearray()
    limit = min(deadline,time.monotonic()+8)
    next_check = time.monotonic()+1
    try:
        # Block cancellation signals across spawn until the child handle exists.
        oldmask = signal.pthread_sigmask(signal.SIG_BLOCK,sigs)
        try:
            proc = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                env=env, start_new_session=True, close_fds=True,
                # This dedicated helper is single-threaded. Restore the parent
                # mask in the forked child so graceful SIGTERM works.
                preexec_fn=lambda: signal.pthread_sigmask(signal.SIG_SETMASK,oldmask))
        finally:
            signal.pthread_sigmask(signal.SIG_SETMASK,oldmask)
        while True:
            guard()
            t = time.monotonic()
            if t >= limit:
                raise Revoked()
            if t >= next_check:
                check(token)
                next_check = time.monotonic()+1
                guard()
            if select.select([proc.stdout],[],[],.1)[0]:
                chunk = os.read(proc.stdout.fileno(),1024)
                if not chunk:
                    break
                data.extend(chunk)
                if len(data) > 8192:
                    raise Revoked()
        while proc.poll() is None:
            guard(.05)
            if time.monotonic() >= limit:
                raise Revoked()
            if time.monotonic() >= next_check:
                check(token);next_check=time.monotonic()+1
        status = proc.returncode
        # Escape control/bidi and invalid Unicode, preserve only actual line breaks.
        output = "".join(c if c == "\n" or c.isprintable() else "\\u%04x" % ord(c) for c in data.decode("utf-8","replace"))
        raw = output.encode("utf-8")
        if len(raw) > 3400:
            output = raw[:3380].decode("utf-8","ignore")+"\n[truncated]"
        return label, output + "\n[exit %d]" % status
    finally:
        if proc is not None:
            # Do not allow repeated foreground interrupts to strand a child.
            oldmask=signal.pthread_sigmask(signal.SIG_BLOCK,sigs)
            try:
                if proc.poll() is None:
                    try: os.killpg(proc.pid,signal.SIGTERM)
                    except ProcessLookupError: pass
                    try: proc.wait(timeout=.15)
                    except subprocess.TimeoutExpired:
                        try: os.killpg(proc.pid,signal.SIGKILL)
                        except ProcessLookupError: pass
                        proc.wait(timeout=.5)
                proc.stdout.close()
            finally:
                signal.pthread_sigmask(signal.SIG_SETMASK,oldmask)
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
    print("[WinkTerm] Ready for one approved action or basic diagnostic batch. Any key cancels.", flush=True)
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
            label, value = diagnose(action) if action in BASIC else explicit(action, token)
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
