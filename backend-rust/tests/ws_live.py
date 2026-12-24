"""Real loopback HTTP/WebSocket lifecycle test; standard library only.

Run against a disposable Rust server and local PTY, never an existing service.
Raw masked frames deliberately allow an incorrect Pong instead of the
automatic correct Pong sent by browser and mainstream WebSocket clients.
"""
import base64
import concurrent.futures
import hashlib
import json
import os
import re
import secrets
import socket
import struct
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
SESSION = "ws-ci-shared"
ORIGIN = "http://127.0.0.1:3000"


def http(port, path, token=None, payload=None, method=None):
    headers = {}
    if token:
        headers["x-access-key"] = token
    if payload is not None:
        headers["content-type"] = "application/json"
    request = urllib.request.Request(
        f"http://127.0.0.1:{port}{path}",
        data=None if payload is None else json.dumps(payload).encode(),
        headers=headers, method=method,
    )
    with urllib.request.urlopen(request, timeout=5) as result:
        return json.load(result)


def issue(port, token, session=SESSION):
    return http(port, "/api/auth/ws-ticket", token, {
        "session_id": session, "terminal_type": "local",
    })["ticket"]


def exact(sock, count, deadline):
    result = bytearray()
    while len(result) < count:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("WebSocket read deadline exceeded")
        sock.settimeout(remaining)
        part = sock.recv(count - len(result))
        if not part:
            raise EOFError("WebSocket peer closed")
        result.extend(part)
    return bytes(result)


def upgrade(port, ticket, session=SESSION, receive_buffer=None, path=None, origin=ORIGIN):
    sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    try:
        sock.settimeout(5)
        if receive_buffer is not None:
            # Set before connect to constrain the negotiated TCP window.
            sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, receive_buffer)
        sock.connect(("127.0.0.1", port))
        key = base64.b64encode(secrets.token_bytes(16)).decode()
        target = path if path is not None else f"/ws/terminal/{session}?type=local&ticket={ticket}"
        sock.sendall((
            f"GET {target} HTTP/1.1\r\n"
            f"Host: 127.0.0.1:{port}\r\nOrigin: {origin}\r\n"
            "Upgrade: websocket\r\nConnection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        ).encode())
        deadline = time.monotonic() + 5
        header = bytearray()
        while not header.endswith(b"\r\n\r\n"):
            header.extend(exact(sock, 1, deadline))
            if len(header) > 16384:
                raise AssertionError("Oversized upgrade response")
        lines = header.decode("ascii").split("\r\n")
        status = int(lines[0].split()[1])
        fields = {name.lower(): value for name, value in (line.split(":", 1) for line in lines[1:] if ":" in line)}
        if status == 101:
            expected = base64.b64encode(hashlib.sha1((key + GUID).encode()).digest()).decode()
            assert fields["sec-websocket-accept"].strip() == expected
            return status, sock
        if status == 429:
            assert int(fields["retry-after"].strip()) >= 1
            assert fields["cache-control"].strip() == "no-store"
        sock.close()
        return status, None
    except BaseException:
        sock.close()
        raise


def recv_frame(sock, deadline):
    first, second = exact(sock, 2, deadline)
    assert not second & 0x80, "Server frames must not be masked"
    length = second & 0x7f
    if length == 126:
        length = struct.unpack("!H", exact(sock, 2, deadline))[0]
    elif length == 127:
        length = struct.unpack("!Q", exact(sock, 8, deadline))[0]
    assert length <= 1024 * 1024, "Unexpectedly large test frame"
    return first & 0x0f, exact(sock, length, deadline)


def send_frame(sock, opcode, payload=b""):
    """Encode a final masked client frame, including extended data lengths."""
    assert opcode in (1, 2, 8, 9, 10)
    length = len(payload)
    assert length <= 1024 * 1024, "Unexpectedly large test frame"
    if opcode >= 8:
        assert length <= 125, "Control frame exceeds 125 bytes"
    if length <= 125:
        header = bytes([0x80 | opcode, 0x80 | length])
    elif length <= 65535:
        header = bytes([0x80 | opcode, 0x80 | 126]) + struct.pack("!H", length)
    else:
        header = bytes([0x80 | opcode, 0x80 | 127]) + struct.pack("!Q", length)
    mask = secrets.token_bytes(4)
    masked = bytes(value ^ mask[i % 4] for i, value in enumerate(payload))
    sock.settimeout(5)
    sock.sendall(header + mask + masked)


def send_control(sock, opcode, payload=b""):
    # Legacy callers also use this helper for short terminal text input.
    assert len(payload) <= 125
    send_frame(sock, opcode, payload)


def verify_frame_encoder():
    class Capture:
        def settimeout(self, seconds):
            assert seconds == 5

        def sendall(self, data):
            self.data = data

    for size in (0, 125, 126, 65535, 65536):
        sink = Capture()
        payload = bytes(i % 256 for i in range(size))
        send_frame(sink, 1, payload)
        wire = sink.data
        assert wire[0] == 0x81 and wire[1] & 0x80
        tag = wire[1] & 0x7f
        if size <= 125:
            assert tag == size
            offset = 2
        elif size <= 65535:
            assert tag == 126 and struct.unpack("!H", wire[2:4])[0] == size
            offset = 4
        else:
            assert tag == 127 and struct.unpack("!Q", wire[2:10])[0] == size
            offset = 10
        mask = wire[offset:offset+4]
        encoded = wire[offset+4:]
        assert len(encoded) == size
        assert bytes(value ^ mask[i % 4] for i, value in enumerate(encoded)) == payload
    for opcode in (8, 9, 10):
        try:
            send_frame(Capture(), opcode, b"x" * 126)
        except AssertionError:
            pass
        else:
            raise AssertionError("Oversized control frame accepted")
    print("PASS: masked frame encoding, extended lengths and control limits", flush=True)


# The real browser terminal responds to ConPTY cursor-position requests.
# The bare WebSocket fixture must do that too; match across frame boundaries.
CURSOR_QUERY = re.compile(rb"\x1b\[\??6n")
VT_CONTROL = re.compile(rb"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b\[[0-?]*[ -/]*[@-~]")

def windows_cursor_replies(sock, received, answered):
    requests = list(CURSOR_QUERY.finditer(received))
    for query in requests[answered:]:
        reply = b"\x1b[?1;1R" if b"?" in query.group() else b"\x1b[1;1R"
        send_control(sock, 1, reply)
    return len(requests)


def windows_shell_ready(sock):
    deadline = time.monotonic() + 20
    received = bytearray()
    answered = 0
    try:
        while not VT_CONTROL.sub(b"", received).rstrip().endswith(b">"):
            opcode, data = recv_frame(sock, deadline)
            assert opcode != 8, "Windows PTY closed before initial prompt"
            if opcode == 9:
                send_control(sock, 10, data)
            elif opcode == 1:
                received.extend(data)
                assert len(received) <= 1024 * 1024
                answered = windows_cursor_replies(sock, received, answered)
    except (TimeoutError, EOFError) as error:
        raise AssertionError(f"Windows prompt unavailable: bytes={len(received)}, cursor_queries={answered}") from error
    print(f"PASS: Windows shell prompt ready; cursor_queries={answered}", flush=True)


def verify_local_input(sock, expected_size=None):
    # The expected result is absent from the literal command, so terminal
    # echo by itself cannot pass either the Windows or Unix check.
    if os.name == "nt":
        left = 10000000 + secrets.randbelow(10000000)
        right = 80000000 + secrets.randbelow(10000000)
        marker = str(left + right).encode("ascii")
        payload = f"set /a {left}+{right}\r".encode("ascii")
    else:
        marker = ("WINKTERM_" + secrets.token_hex(8)).encode()
        payload = b"printf '%s%s\\n' 'WINKTERM_' '" + marker[9:] + b"'\r"
    if expected_size is not None:
        assert os.name != "nt"
        payload = b"stty size; " + payload
    assert marker not in payload
    send_control(sock, 1, payload)
    deadline = time.monotonic() + 20
    received = bytearray()
    answered = 0
    try:
        while marker not in (VT_CONTROL.sub(b"", received) if os.name == "nt" else received):
            opcode, data = recv_frame(sock, deadline)
            assert opcode != 8, "PTY closed before queued command ran"
            if opcode == 9:
                send_control(sock, 10, data)
            elif opcode == 1:
                received.extend(data)
                assert len(received) <= 1024 * 1024
                if os.name == "nt":
                    answered = windows_cursor_replies(sock, received, answered)
    except (TimeoutError, EOFError) as error:
        raise AssertionError(f"PTY command result missing: bytes={len(received)}, cursor_queries={answered}") from error
    if expected_size is not None:
        rows, cols = expected_size
        assert f"{rows} {cols}".encode() in received, "PTY reported unexpected dimensions"
        print(f"PASS: actual PTY size is {rows} rows x {cols} columns", flush=True)
    print("PASS: queued local PTY input executes and returns output", flush=True)


def next_ping(sock, timeout):
    deadline = time.monotonic() + timeout
    while True:
        opcode, payload = recv_frame(sock, deadline)
        if opcode == 9:
            assert len(payload) == 16
            return payload
        assert opcode != 8, "Unexpected close before heartbeat"


def healthy(sock):
    first = next_ping(sock, 30)
    send_control(sock, 10, first)
    second = next_ping(sock, 30)
    assert first != second, "Heartbeat nonce was reused"
    send_control(sock, 10, second)
    print("PASS: matching Pong keeps real socket alive across two heartbeats", flush=True)


def wrong_pong(sock):
    nonce = next_ping(sock, 30)
    sent_at = time.monotonic()
    send_control(sock, 10, bytes([nonce[0] ^ 1]) + nonce[1:])
    deadline = sent_at + 24
    try:
        while True:
            opcode, _ = recv_frame(sock, deadline)
            if opcode == 8:
                break
    except (EOFError, ConnectionResetError):
        pass
    # A normal loopback connection must survive long enough to exercise
    # the pending heartbeat deadline, not fail immediately for another reason.
    elapsed = time.monotonic() - sent_at
    assert 10 <= elapsed <= 24, f"Unexpected wrong-Pong close timing: {elapsed:.2f}s"
    print(f"PASS: wrong Pong did not renew liveness ({elapsed:.2f}s)", flush=True)


def wait_for_socket(port, token):
    deadline = time.monotonic() + 5
    while True:
        status, sock = upgrade(port, issue(port, token))
        if status == 101:
            return sock
        assert status == 429 and time.monotonic() < deadline, f"Reconnect failed: {status}"
        time.sleep(0.2)


def exercise(port, tokens):
    opened = []
    try:
        for index in range(8):
            for _ in range(4):
                status, sock = upgrade(port, issue(port, tokens[index]))
                assert status == 101, f"Expected upgrade, got {status}"
                opened.append(sock)
            if index == 0:
                rejected = issue(port, tokens[0], "ws-ci-must-not-spawn")
                assert upgrade(port, rejected, "ws-ci-must-not-spawn")[0] == 429
                assert upgrade(port, rejected, "ws-ci-must-not-spawn")[0] == 401
                print("PASS: fifth socket denied; rejected ticket consumed", flush=True)
        rejected = issue(port, tokens[8], "ws-ci-must-not-spawn")
        assert upgrade(port, rejected, "ws-ci-must-not-spawn")[0] == 429
        sessions = http(port, "/api/sessions", tokens[0])["sessions"]
        assert {item["id"] for item in sessions} == {SESSION}, "Rejected upgrade spawned a PTY"
        print("PASS: 32 real sockets admitted; global cap denies ninth owner", flush=True)

        keep, bad = opened[:2]
        for sock in opened[2:]:
            sock.close()
        opened = [keep, bad]
        # Prove capacity freed after abrupt TCP close while keeping two
        # sockets on the same PTY; the wrong-Pong test runs concurrently.
        extra = wait_for_socket(port, tokens[0])
        extra.close()
        verify_local_input(keep)
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            tasks = [pool.submit(healthy, keep), pool.submit(wrong_pong, bad)]
            for task in tasks:
                task.result(timeout=65)
        bad.close()
        # The timed-out socket must no longer consume an owner slot.
        for _ in range(3):
            status, sock = upgrade(port, issue(port, tokens[0]))
            assert status == 101, f"Expected freed capacity, got {status}"
            opened.append(sock)
        assert upgrade(port, issue(port, tokens[0]))[0] == 429
        print("PASS: disconnect and heartbeat timeout release actual socket permits", flush=True)
    finally:
        for sock in opened:
            sock.close()
        http(port, f"/api/sessions/{SESSION}", tokens[0], method="DELETE")


def exercise_backpressure(port, tokens, log_path):
    pressure_session = "ws-ci-pressure"
    sockets = []
    try:
        # Keep three healthy attachments for the same account, reserving
        # its final slot for the slow client on a separate PTY.
        for _ in range(3):
            status, sock = upgrade(port, issue(port, tokens[0]))
            assert status == 101
            sockets.append(sock)
        verify_local_input(sockets[0])
        status, slow = upgrade(port, issue(port, tokens[0], pressure_session),
                               pressure_session, receive_buffer=4096)
        assert status == 101
        sockets.append(slow)
        connected_at = time.monotonic()
        assert upgrade(port, issue(port, tokens[0]))[0] == 429
        # A finite, paced 32 MiB fixture, not an infinite yes process.
        # The slow client will not read even a single frame after upgrade.
        command = b"python3 -c 'import os,time;[(os.write(1,b\"x\"*65536),time.sleep(.01)) for _ in range(512)]'\r"
        send_control(slow, 1, command)
        with open(log_path, "rb") as log:
            assert b"WebSocket send deadline exceeded" not in log.read()
        verify_local_input(sockets[0])
        # Prove actual send timeout before the first heartbeat is due,
        # rather than treating an arbitrary disconnect as a success.
        deadline = connected_at + 18
        while True:
            assert http(port, "/health")["engine"] == "rust"
            with open(log_path, "rb") as log:
                if b"WebSocket send deadline exceeded" in log.read():
                    break
            assert time.monotonic() < deadline, "Slow reader did not trigger send timeout"
            time.sleep(0.2)
        while True:
            status, recovered = upgrade(port, issue(port, tokens[0]))
            if status == 101:
                sockets.append(recovered)
                break
            assert status == 429 and time.monotonic() < deadline, "Slow socket slot not reclaimed"
            time.sleep(0.2)
        elapsed = time.monotonic() - connected_at
        assert elapsed < 18, "Capacity was not reclaimed before heartbeat"
        assert upgrade(port, issue(port, tokens[0]))[0] == 429
        verify_local_input(sockets[0])
        verify_local_input(recovered)
        print(f"PASS: real slow reader send timeout and slot reuse ({elapsed:.2f}s); healthy PTY remains responsive", flush=True)
    finally:
        for sock in sockets:
            sock.close()
        for session in (pressure_session, SESSION):
            try:
                http(port, f"/api/sessions/{session}", tokens[0], method="DELETE")
            except urllib.error.HTTPError as error:
                if error.code != 404:
                    raise


def exercise_smoke(port, token):
    # One real PTY, not the Linux-only capacity/heartbeat benchmark.
    try:
        http(port, "/api/sessions")
        raise AssertionError("Unauthenticated session listing accepted")
    except urllib.error.HTTPError as error:
        assert error.code == 401
    assert http(port, "/api/auth/status", token)["authenticated"]
    ticket = issue(port, token)
    status, sock = upgrade(port, ticket)
    assert status == 101
    try:
        assert upgrade(port, ticket)[0] == 401, "Ticket was reusable"
        if os.name == "nt":
            windows_shell_ready(sock)
        verify_local_input(sock)
        # Send actual ESC, not a literal backslash-x1b string.
        resize = b"\x1b[8;30;100t"
        assert resize[0] == 27
        send_control(sock, 1, resize)
        verify_local_input(sock, (30, 100) if os.name != "nt" else None)
        assert SESSION in {s["id"] for s in http(port, "/api/sessions", token)["sessions"]}
    finally:
        sock.close()
        assert http(port, f"/api/sessions/{SESSION}", token, method="DELETE")["ok"]
    assert SESSION not in {s["id"] for s in http(port, "/api/sessions", token)["sessions"]}
    print("PASS: native PTY startup, ticket replay rejection, input/output, resize request and close", flush=True)


def main():
    binary = os.path.abspath(sys.argv[1])
    # This is isolated CI. Reserve an ephemeral port; the bind/release race
    # is checked by requiring our child to stay alive through readiness.
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    tokens = [secrets.token_hex(32) for _ in range(9)]
    with tempfile.TemporaryDirectory(prefix="winkterm-ws-ci-") as fixture:
        env = {key: value for key, value in os.environ.items() if not key.upper().startswith("WINKTERM_")}
        database_dir = fixture
        if os.name == "nt":
            # Match the existing vault CLI fixture, retaining ACL checks.
            database_dir = os.path.join(fixture, "private")
            subprocess.run([binary, "vault-init-private-dir", "--output", database_dir],
                           env=env, check=True, timeout=20)
        env.update({
            "WINKTERM_BIND": f"127.0.0.1:{port}",
            "WINKTERM_DB_PATH": os.path.join(database_dir, "fixture.sqlite3"),
            "WINKTERM_ALLOWED_ORIGINS": ORIGIN,
            "WINKTERM_RBAC_USERS_JSON": json.dumps([
                {"id": f"admin-{i}", "role": "admin", "token": token}
                for i, token in enumerate(tokens)
            ]),
            "RUST_LOG": "warn",
        })
        if "--smoke" in sys.argv[2:]:
            # Use predictable shells for the disposable fixture, not the
            # user's configured interactive shell or startup scripts.
            if os.name == "nt":
                env["COMSPEC"] = os.path.join(env.get("SystemRoot", r"C:\Windows"), "System32", "cmd.exe")
            else:
                env["SHELL"] = "/bin/sh"
            env["RUST_LOG"] = "winkterm_rust=info"
        log_path = os.path.join(fixture, "backend.log")
        with open(log_path, "wb") as output, subprocess.Popen(
                [binary], env=env, stdin=subprocess.DEVNULL,
                stdout=output, stderr=subprocess.STDOUT) as server:
            try:
                deadline = time.monotonic() + 15
                while True:
                    assert server.poll() is None, "Disposable backend exited"
                    try:
                        assert http(port, "/health")["engine"] == "rust"
                        break
                    except (OSError, urllib.error.URLError):
                        if time.monotonic() >= deadline:
                            raise
                        time.sleep(0.1)
                assert server.poll() is None
                if "--smoke" in sys.argv[2:]:
                    exercise_smoke(port, tokens[0])
                elif "--metrics" in sys.argv[2:]:
                    # When run as a script, share helpers with the imported
                    # metrics module without running main a second time.
                    sys.modules["ws_live"] = sys.modules[__name__]
                    from ws_metrics import exercise_metrics
                    profile = sys.argv[sys.argv.index("--profile") + 1] if "--profile" in sys.argv[2:] else "debug"
                    exercise_metrics(port, tokens, server.pid,
                                     sys.argv[sys.argv.index("--metrics") + 1],
                                     binary, profile)
                elif "--backpressure" in sys.argv[2:]:
                    exercise_backpressure(port, tokens, log_path)
                else:
                    exercise(port, tokens)
            except Exception:
                if "--smoke" in sys.argv[2:]:
                    print(f"Disposable backend status: {server.poll()}", flush=True)
                    # Fixture-only logs; no terminal input/output dumped.
                    with open(log_path, "rb") as diagnostics:
                        diagnostics.seek(max(0, os.path.getsize(log_path) - 8192))
                        summary = diagnostics.read().decode("utf-8", errors="replace")
                    for token in tokens:
                        summary = summary.replace(token, "[REDACTED]")
                    print(summary, flush=True)
                raise
            finally:
                if server.poll() is None:
                    server.terminate()
                    try:
                        server.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        server.kill()
                        server.wait()


if __name__ == "__main__":
    main()
