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


def upgrade(port, ticket, session=SESSION):
    sock = socket.create_connection(("127.0.0.1", port), timeout=5)
    try:
        key = base64.b64encode(secrets.token_bytes(16)).decode()
        sock.sendall((
            f"GET /ws/terminal/{session}?type=local&ticket={ticket} HTTP/1.1\r\n"
            f"Host: 127.0.0.1:{port}\r\nOrigin: {ORIGIN}\r\n"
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


def send_control(sock, opcode, payload=b""):
    assert len(payload) <= 125
    mask = secrets.token_bytes(4)
    masked = bytes(value ^ mask[i % 4] for i, value in enumerate(payload))
    sock.settimeout(5)
    sock.sendall(bytes([0x80 | opcode, 0x80 | len(payload)]) + mask + masked)


def verify_local_input(sock):
    # Split the marker so terminal echo of the command cannot pass the test.
    payload = b"printf '%s%s\\n' 'WINKTERM_' 'PTY_OK'\r"
    mask = secrets.token_bytes(4)
    masked = bytes(value ^ mask[i % 4] for i, value in enumerate(payload))
    sock.settimeout(5)
    sock.sendall(bytes([0x81, 0x80 | len(payload)]) + mask + masked)
    deadline = time.monotonic() + 10
    received = bytearray()
    while b"WINKTERM_PTY_OK" not in received:
        opcode, data = recv_frame(sock, deadline)
        assert opcode != 8, "PTY closed before queued command ran"
        if opcode == 9:
            send_control(sock, 10, data)
        elif opcode == 1:
            received.extend(data)
            assert len(received) <= 1024 * 1024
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
        env.update({
            "WINKTERM_BIND": f"127.0.0.1:{port}",
            "WINKTERM_DB_PATH": os.path.join(fixture, "fixture.sqlite3"),
            "WINKTERM_ALLOWED_ORIGINS": ORIGIN,
            "WINKTERM_RBAC_USERS_JSON": json.dumps([
                {"id": f"admin-{i}", "role": "admin", "token": token}
                for i, token in enumerate(tokens)
            ]),
            "RUST_LOG": "warn",
        })
        with subprocess.Popen([binary], env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as server:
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
                exercise(port, tokens)
            finally:
                server.terminate()
                try:
                    server.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    server.kill()
                    server.wait()


if __name__ == "__main__":
    main()
