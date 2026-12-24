"""Real HTTP/WebSocket -> verified OpenSSH -> synthetic loopback RFB.
No real desktop, no external service, no credentials outside disposable CI.
"""
import contextlib
import concurrent.futures
import json
import os
from pathlib import Path
import secrets
import select
import socket
import sys
import tempfile
import time

from ai_vault_live import backend, key_file
from chat_live import api_request, expect_http_error
from ws_live import ORIGIN, exact, recv_frame, send_frame, upgrade


def listener():
    for port in range(5900, 6000):
        sock = socket.socket()
        try:
            sock.bind(("127.0.0.1", port))
            sock.listen(2)
            sock.settimeout(15)
            return sock
        except OSError:
            sock.close()
    raise RuntimeError("No fixture port")


def read_binary(sock, expected):
    data = bytearray()
    deadline = time.monotonic() + 10
    while len(data) < len(expected):
        opcode, payload = recv_frame(sock, deadline)
        if opcode == 9:
            send_frame(sock, 10, payload)
        else:
            assert opcode == 2, opcode
            data.extend(payload)
    assert bytes(data) == expected


def expect_closed(sock):
    deadline = time.monotonic() + 10
    try:
        while True:
            opcode, payload = recv_frame(sock, deadline)
            if opcode == 8:
                return
            if opcode == 9:
                send_frame(sock, 10, payload)
            else:
                raise AssertionError("Unexpected data after closure request")
    except (EOFError, ConnectionResetError):
        return


def exercise(binary, directory):
    with socket.socket() as reserve:
        reserve.bind(("127.0.0.1", 0))
        port = reserve.getsockname()[1]
    admin, owner, other = [secrets.token_hex(32) for _ in range(3)]
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("WINKTERM_")}
    env.update({
        "WINKTERM_BIND": f"127.0.0.1:{port}",
        "WINKTERM_DB_PATH": str(directory / "vnc.sqlite3"),
        "WINKTERM_VAULT_KEY_FILE": key_file(directory / "master.key"),
        "WINKTERM_ALLOWED_ORIGINS": ORIGIN,
        "WINKTERM_RBAC_USERS_JSON": json.dumps([
            {"id":"admin","role":"admin","token":admin},
            {"id":"owner","role":"operator","token":owner},
            {"id":"other","role":"operator","token":other},
        ]),
    })
    def connect(ticket, credential, target_port, session="vnc-ci", origin=ORIGIN, receive_buffer=None):
        return upgrade(port, ticket, path=f"/ws/vnc/{session}?ticket={ticket}&credential_id={credential}&port={target_port}", origin=origin, receive_buffer=receive_buffer)
    with backend(binary, env, port):
        assert connect("invalid", "invalid", 5901)[0] == 404

    host = {"host":"127.0.0.1","port":23222}
    env["WINKTERM_VNC_EXPERIMENTAL"] = "1"
    with backend(binary, env, port), listener() as remote:
        vnc_port = remote.getsockname()[1]
        fingerprint = os.environ["WINKTERM_SSH_E2E_FINGERPRINT"]
        probe = api_request(port, "/api/ssh/host-key/probe", admin, host)
        assert probe["fingerprint_sha256"] == fingerprint
        assert api_request(port, "/api/ssh/host-key/trust", admin,
            dict(host, expected_fingerprint_sha256=fingerprint))["trust"] == "trusted"
        credential = api_request(port, "/api/ssh/credentials", owner, dict(host,
            label="VNC fixture", username="winktermtest", auth_type="password",
            password=os.environ["WINKTERM_SSH_E2E_PASSWORD"]))["credential"]["id"]
        body = {"session_id":"vnc-ci","credential_id":credential,"port":vnc_port}
        def ticket(key=owner):
            return api_request(port, "/api/auth/vnc-ticket", key, body)["ticket"]
        expect_http_error(404, lambda: ticket(other))
        expect_http_error(404, lambda: ticket(admin))
        bad = ticket()
        wrong_port = 5900 if vnc_port != 5900 else 5901
        assert connect(bad, credential, wrong_port)[0] == 401
        assert connect(bad, credential, vnc_port)[0] == 401
        bad = ticket()
        assert connect(bad, credential, vnc_port, session="wrong")[0] == 401
        assert connect(bad, credential, vnc_port)[0] == 401
        good = ticket()
        assert connect(good, credential, vnc_port, origin="http://wrong.invalid")[0] == 403

        def attach(key=owner, receive_buffer=None):
            deadline = time.monotonic() + 8
            while True:
                status, sock = connect(ticket(key), credential, vnc_port, receive_buffer=receive_buffer)
                if status == 101:
                    return sock
                assert status == 429 and time.monotonic() < deadline, status
                time.sleep(0.5)

        # Each malformed frame is tested only after a successful RFB banner,
        # ensuring it hits the running relay rather than the setup gate.
        def reject_frame(opcode, payload):
            def peer():
                with remote.accept()[0] as sock:
                    sock.sendall(b"RFB 003.008\n")
                    sock.settimeout(10)
                    assert sock.recv(1) == b"", "Invalid payload reached RFB or tunnel stayed open"
            with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
                future = pool.submit(peer)
                with contextlib.closing(attach()) as sock:
                    read_binary(sock, b"RFB 003.008\n")
                    send_frame(sock, opcode, payload)
                    expect_closed(sock)
                future.result(timeout=12)

        def remote_peer():
            with remote.accept()[0] as peer:
                peer.sendall(b"RFB 003.008\n")
                assert exact(peer, 4, time.monotonic() + 10) == bytes([0,255,128,1])
                peer.sendall(bytes([8,0,255,9]))
                peer.settimeout(10)
                assert peer.recv(1) == b"", "Tunnel remained open after clean close"

        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            future = pool.submit(remote_peer)
            status, sock = connect(good, credential, vnc_port)
            assert status == 101
            with contextlib.closing(sock):
                assert connect(good, credential, vnc_port)[0] == 401
                read_binary(sock, b"RFB 003.008\n")
                # A second fresh capability cannot replace a live actor.
                duplicate = ticket()
                assert connect(duplicate, credential, vnc_port)[0] == 429
                assert connect(duplicate, credential, vnc_port)[0] == 401
                send_frame(sock, 2, bytes([0,255,128,1]))
                read_binary(sock, bytes([8,0,255,9]))
                send_frame(sock, 8)
                expect_closed(sock)
            future.result(timeout=12)

        reject_frame(1, b"not RFB")
        reject_frame(2, bytes(16 * 1024 + 1))
        print("PASS: clean close, text and oversized binary rejection; same-session recovery", flush=True)

        # Stall the actual SSH handshake on a private loopback socket.
        # No SSH banner/key is sent by this fixture, so authentication
        # cannot start. Wait for accept before cancelling the browser.
        with socket.socket() as stalled:
            stalled.bind(("127.0.0.1", 0))
            stalled.listen(1)
            stalled.settimeout(10)
            slow_credential = api_request(port, "/api/ssh/credentials", owner, {
                "host":"127.0.0.1", "port":stalled.getsockname()[1],
                "label":"Stalled SSH handshake fixture", "username":"winktermtest",
                "auth_type":"password", "password":"disposable-not-used",
            })["credential"]["id"]
            slow_body = dict(body, credential_id=slow_credential)
            slow_ticket = api_request(port, "/api/auth/vnc-ticket", owner, slow_body)["ticket"]
            status, pending = connect(slow_ticket, slow_credential, vnc_port)
            assert status == 101
            with contextlib.closing(pending), stalled.accept()[0] as fake_ssh:
                duplicate = ticket()
                assert connect(duplicate, credential, vnc_port)[0] == 429
                # Abrupt TCP disconnect, not a graceful application close.
                # The SSH peer is still holding the incomplete handshake.
                pending.shutdown(socket.SHUT_RDWR)
                pending.close()
                # Release the simulated blocked handshake. The next
                # real attach must reclaim the same owner/session slot.
            api_request(port, "/api/ssh/credentials/" + slow_credential, owner, method="DELETE")

        def reconnect_peer():
            with remote.accept()[0] as peer:
                peer.sendall(b"RFB 003.008\n")
                peer.settimeout(10)
                assert peer.recv(1) == b"", "Reconnected tunnel remained open"
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            future = pool.submit(reconnect_peer)
            with contextlib.closing(attach()) as sock:
                read_binary(sock, b"RFB 003.008\n")
                send_frame(sock, 8)
                expect_closed(sock)
            future.result(timeout=12)
        print("PASS: disconnect during accepted SSH handshake; same-session recovery", flush=True)

        # A real client TCP window, constrained before the handshake,
        # not just an unread in-process Actor queue. Never drain the
        # browser socket until the remote has observed teardown.
        def slow_peer():
            with remote.accept()[0] as peer:
                peer.sendall(b"RFB 003.008\n")
                assert exact(peer, 1, time.monotonic() + 10) == b"!"
                peer.settimeout(0.25)
                block = b"\xA5" * 65536
                sent = 0
                deadline = time.monotonic() + 25
                while time.monotonic() < deadline and sent < 32 * 1024 * 1024:
                    readable, _, _ = select.select([peer], [], [], 0)
                    if readable:
                        try:
                            assert peer.recv(1) == b"", "Unexpected browser input"
                        except ConnectionResetError:
                            pass
                        return sent
                    try:
                        n = peer.send(block[:min(len(block), 32 * 1024 * 1024 - sent)])
                        assert n > 0
                        sent += n
                    except TimeoutError:
                        continue
                    except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError):
                        return sent
                raise AssertionError("Slow TCP client did not cause autonomous SSH teardown")

        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            future = pool.submit(slow_peer)
            with contextlib.closing(attach(receive_buffer=4096)) as sock:
                read_binary(sock, b"RFB 003.008\n")
                send_frame(sock, 2, b"!")
                start = time.monotonic()
                sent = future.result(timeout=28)
                elapsed = time.monotonic() - start
                assert sent > 0
                print(f"PASS: unread TCP client caused remote teardown in {elapsed:.2f}s ({sent} bytes accepted by fixture TCP)", flush=True)
                # Keep the unread client open while demonstrating that the
                # worker reservation has been released, not just hidden.
                with concurrent.futures.ThreadPoolExecutor(max_workers=1) as recovery:
                    peer = recovery.submit(reconnect_peer)
                    with contextlib.closing(attach()) as again:
                        read_binary(again, b"RFB 003.008\n")
                        send_frame(again, 8)
                        expect_closed(again)
                    peer.result(timeout=12)
        print("PASS: slow-client reservation recovered without closing old client first", flush=True)

        # Large exact binary stream, plus paced bidirectional chunks. Do not
        # use the input queue as an unbounded burst buffer.
        block = bytes(range(256)) * 64
        bulk = block * 64
        def bulk_peer():
            with remote.accept()[0] as peer:
                peer.settimeout(10)
                peer.sendall(b"RFB 003.008\n")
                assert exact(peer, 1, time.monotonic() + 10) == b"!"
                peer.sendall(bulk)
                for i in range(8):
                    payload = bytes([i]) + block[1:]
                    assert exact(peer, len(payload), time.monotonic() + 10) == payload
                    peer.sendall(payload)
                peer.settimeout(10)
                assert peer.recv(1) == b"", "Rotated token left remote connection open"

        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            future = pool.submit(bulk_peer)
            with contextlib.closing(attach()) as sock:
                read_binary(sock, b"RFB 003.008\n")
                start = time.monotonic()
                send_frame(sock, 2, b"!")
                read_binary(sock, bulk)
                elapsed = time.monotonic() - start
                print(f"PASS: 1 MiB exact RFB output, observed {1 / max(elapsed, 0.001):.2f} MiB/s (loopback fixture, not benchmark)", flush=True)
                for i in range(8):
                    payload = bytes([i]) + block[1:]
                    send_frame(sock, 2, payload)
                    read_binary(sock, payload)
                stale = ticket()
                rotated = api_request(port, "/api/admin/accounts/owner/rotate", admin, method="POST")
                assert rotated["rotated"] is True
                new_key = rotated["token"]
                assert new_key != owner
                expect_closed(sock)
                assert connect(stale, credential, vnc_port)[0] == 401
                expect_http_error(401, lambda: ticket(owner))
            future.result(timeout=12)
        print("PASS: bidirectional 16 KiB chunks and live account token rotation", flush=True)

        def deletion_peer():
            with remote.accept()[0] as peer:
                peer.sendall(b"RFB 003.008\n")
                peer.settimeout(10)
                assert peer.recv(1) == b"", "Tunnel remained open after deletion"
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            future = pool.submit(deletion_peer)
            with contextlib.closing(attach(new_key)) as sock:
                read_binary(sock, b"RFB 003.008\n")
                stale = ticket(new_key)
                api_request(port, "/api/ssh/credentials/" + credential, new_key, method="DELETE")
                expect_closed(sock)
                assert connect(stale, credential, vnc_port)[0] == 404
                assert connect(stale, credential, vnc_port)[0] == 401
            future.result(timeout=12)
    print("PASS: opt-in VNC upgrade, exact ticket scope, binary relay and credential deletion", flush=True)


if __name__ == "__main__":
    assert os.environ.get("WINKTERM_SSH_E2E") == "1", "Requires disposable OpenSSH fixture"
    with tempfile.TemporaryDirectory(prefix="winkterm-vnc-ws-") as tmp:
        exercise(str(Path(sys.argv[1]).resolve()), Path(tmp))
