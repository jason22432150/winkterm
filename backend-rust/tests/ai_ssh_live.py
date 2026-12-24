"""Real AI Chat WebSocket -> verified loopback OpenSSH actor.
Only disposable CI account, fixed fixture commands and mock inference.
Remote cancellation is NOT asserted to kill remote processes.
"""
import base64
import contextlib
import json
import os
from pathlib import Path
import secrets
import socket
import sys
import tempfile
import threading
import time

from ai_preview_live import Provider, COMMANDS
from ai_vault_live import backend
from chat_live import api_request, chat_ticket, connect, event, hello, send, expect_http_error
from ws_live import upgrade, recv_frame, send_control


def exercise(binary, directory, port, provider, enabled, marker):
    admin, owner, other = [secrets.token_hex(32) for _ in range(3)]
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("WINKTERM_")}
    env.update({
        "WINKTERM_BIND": f"127.0.0.1:{port}",
        "WINKTERM_DB_PATH": str(directory / ("enabled.sqlite" if enabled else "disabled.sqlite")),
        "WINKTERM_RBAC_USERS_JSON": json.dumps([
            {"id":"admin","role":"admin","token":admin},
            {"id":"owner","role":"operator","token":owner},
            {"id":"other","role":"operator","token":other}]),
        "WINKTERM_AI_PROFILES_JSON": json.dumps([{
            "provider":"openai","model":"ask-fixture","default":True,
            "base_url":f"http://127.0.0.1:{provider.server_port}/v1"}]),
    })
    if enabled:
        env["WINKTERM_AI_SSH_EXEC"] = "1"
    expected = []
    password = os.environ["WINKTERM_SSH_E2E_PASSWORD"]
    fingerprint = os.environ["WINKTERM_SSH_E2E_FINGERPRINT"]
    host = {"host":"127.0.0.1","port":23222}

    def route(policy):
        assert api_request(port, "/api/ai/routes/ask", admin,
            {"mode":"ask","provider":"openai","model":"ask-fixture","approval":policy}, method="PUT")["saved"]

    def new_target(name):
        result = api_request(port, "/api/ssh/sessions", owner,
            dict(host, session_id=name, username="winktermtest", password=password), method="POST")
        return {"type":"ssh","session_id":name,"connection_id":result["connection_id"]}

    def terminal_ticket(target):
        return api_request(port, "/api/auth/ws-ticket", owner, {
            "terminal_type":"ssh","session_id":target["session_id"],
            "connection_id":target["connection_id"]})["ticket"]

    def attach(target):
        ticket = terminal_ticket(target)
        status, sock = upgrade(port, ticket, path="/ws/terminal/" + target["session_id"] +
            "?type=ssh&connection_id=" + target["connection_id"] + "&ticket=" + ticket)
        assert status == 101
        return sock

    def chat(token):
        status, sock = connect(port, chat_ticket(port, token))
        assert status == 101
        hello(sock, model="ask-fixture")
        return sock

    def propose(sock, target, prompt, scope="independent_ssh"):
        send(sock, type="preview_tool", mode="ask", conv_id=prompt,
             content=prompt, target=target, scope=scope)
        assert event(sock)["type"] == "tool_preview_start"
        notice = event(sock)
        assert notice["type"] == "tool_approval", notice
        assert notice["scope"] == scope and notice["target"] == target
        assert notice["command"] == COMMANDS[prompt]
        assert notice["execution_available"] == (enabled and scope == "independent_ssh")
        assert "execution_cwd" not in notice
        if scope == "independent_ssh":
            assert "interactive terminal pauses" in notice["execution_notice"]
            assert "termination is not guaranteed" in notice["execution_notice"]
        expected.append(prompt)
        return notice["approval_id"]

    def decide(sock, aid, status, approved=True, scope="independent_ssh"):
        payload = dict(type="tool_decision", approval_id=aid, approved=approved)
        if scope is not None:
            payload["scope"] = scope
        send(sock, **payload)
        response = event(sock)
        assert response == {"type":"tool_approval_result","approval_id":aid,"status":status}, response

    def complete(sock, aid, stdout, stderr, code):
        for stream, wanted in [("stdout", stdout), ("stderr", stderr)]:
            output = event(sock)
            assert output["type"] == "tool_execution_output" and output["approval_id"] == aid, output
            assert output["stream"] == stream and output["encoding"] == "base64"
            assert base64.b64decode(output["data"], validate=True) == wanted
        assert event(sock) == {"type":"tool_execution_result","approval_id":aid,
                              "status":"completed","exit_code":code}

    def close_requested(sock, aid):
        result = event(sock)
        assert result["type"] == "tool_execution_result" and result["approval_id"] == aid, result
        assert result["status"] in ("cancellation_requested", "failed", "invalidated"), result
        assert result["exit_code"] is None

    def wait_actor_closed(target):
        import urllib.error
        deadline = time.monotonic() + 8
        while True:
            try:
                terminal_ticket(target)
            except urllib.error.HTTPError as error:
                assert error.code == 404, error.code
                return
            assert time.monotonic() < deadline, "SSH actor remained attachable"
            time.sleep(0.1)

    def release_closed_target(target):
        # A 404 ticket proves the actor is no longer attachable, but its
        # registry slot may survive until the periodic reaper. Explicitly
        # release the original owner's capability before starting another
        # fixture, without increasing the three-session owner quota.
        import urllib.error
        import urllib.request
        request = urllib.request.Request(
            f"http://127.0.0.1:{port}/api/sessions/" + target["session_id"],
            headers={"x-access-key": owner,
                     "x-ssh-connection-id": target["connection_id"]},
            method="DELETE",
        )
        try:
            with urllib.request.urlopen(request, timeout=5) as response:
                assert response.status == 200
                assert json.load(response) == {"ok": True, "session_id": target["session_id"]}
        except urllib.error.HTTPError as error:
            # The periodic reaper may already have removed this exact slot.
            assert error.code == 404, error.code
        expect_http_error(404, lambda: terminal_ticket(target))

    def wait_ready(path):
        deadline = time.monotonic() + 5
        while not path.exists():
            assert time.monotonic() < deadline, "Remote readiness marker missing"
            time.sleep(0.02)

    with provider.mutex:
        offset = len(provider.requests)
    with backend(binary, env, port), contextlib.ExitStack() as stack:
        probe = api_request(port, "/api/ssh/host-key/probe", admin, host)
        assert probe["fingerprint_sha256"] == fingerprint and probe["trust"] == "unknown"
        trust = api_request(port, "/api/ssh/host-key/trust", admin,
            dict(host, expected_fingerprint_sha256=fingerprint))
        assert trust["trust"] == "trusted"
        route("ask")
        target = new_target("ai-ssh-fixture")
        terminal = stack.enter_context(contextlib.closing(attach(target)))
        sock = stack.enter_context(contextlib.closing(chat(owner)))
        if not enabled:
            decide(sock, propose(sock, target, "ssh-once"), "approved_not_executed")
            assert not marker.exists()
        else:
            # Neither a different operator nor an administrator may select
            # another owner's target, even with the full capability.
            for token in [admin, other]:
                with contextlib.closing(chat(token)) as foreign:
                    send(foreign, type="preview_tool", mode="ask", conv_id="foreign",
                         content="must-not-send", target=target, scope="independent_ssh")
                    assert event(foreign) == {"type":"error","message":"Terminal target unavailable"}
            aid = propose(sock, target, "ssh-once")
            assert not marker.exists()
            with contextlib.closing(chat(owner)) as another:
                send(another, type="tool_decision", approval_id=aid, approved=True, scope="independent_ssh")
                assert event(another) == {"type":"error","message":"No matching tool approval"}
            assert not marker.exists()
            decide(sock, aid, "execution_queued")
            complete(sock, aid, b"ssh-private-out", b"ssh-private-err", 7)
            assert marker.read_bytes() == b"x"
            send(sock, type="tool_decision", approval_id=aid, approved=True, scope="independent_ssh")
            assert event(sock)["type"] == "error"
            decide(sock, propose(sock, target, "ssh-once"), "denied", approved=False)
            decide(sock, propose(sock, target, "ssh-once", "preview_only"),
                   "approved_not_executed", scope=None)
            decide(sock, propose(sock, target, "ssh-once"), "invalidated", scope=None)
            aid = propose(sock, target, "ssh-once")
            route("deny")
            decide(sock, aid, "invalidated")
            route("ask")
            assert marker.read_bytes() == b"x"
            # Interactive PTY recovers, and independent output is not replayed.
            send_control(terminal, 1, b"printf 'ssh-%s\\n' 'pty-resumed'\n")
            deadline = time.monotonic() + 6
            received = bytearray()
            while b"ssh-pty-resumed" not in received:
                opcode, data = recv_frame(terminal, deadline)
                if opcode == 9:
                    send_control(terminal, 10, data)
                elif opcode == 1:
                    received.extend(data)
                    assert len(received) < 512 * 1024
                else:
                    raise AssertionError(f"PTY unexpectedly closed: {opcode}")
            assert b"ssh-private-out" not in received and b"ssh-private-err" not in received
            print("PASS: owned SSH exec, exact-once side effect, replay, denial, scope, route and PTY isolation", flush=True)

            aid = propose(sock, target, "ssh-clean")
            decide(sock, aid, "execution_queued")
            complete(sock, aid, b"", b"", 0)
            assert not marker.exists()

            # Readiness marker proves the remote command actually started;
            # it removes its own marker, without assuming a remote kill.
            aid = propose(sock, target, "ssh-stop")
            decide(sock, aid, "execution_queued")
            wait_ready(Path(str(marker) + "-stop"))
            send(sock, type="stop")
            close_requested(sock, aid)
            wait_actor_closed(target)
            release_closed_target(target)
            terminal.close()

            target = new_target("ai-ssh-disconnect")
            with contextlib.closing(chat(owner)) as detached:
                aid = propose(detached, target, "ssh-disconnect")
                decide(detached, aid, "execution_queued")
                wait_ready(Path(str(marker) + "-disconnect"))
                detached.shutdown(socket.SHUT_RDWR)
            wait_actor_closed(target)
            release_closed_target(target)

            target = new_target("ai-ssh-route")
            aid = propose(sock, target, "ssh-route")
            decide(sock, aid, "execution_queued")
            wait_ready(Path(str(marker) + "-route"))
            route("deny")
            close_requested(sock, aid)
            wait_actor_closed(target)
            release_closed_target(target)
            route("ask")

            target = new_target("ai-ssh-revoke")
            aid = propose(sock, target, "ssh-revoke")
            decide(sock, aid, "execution_queued")
            wait_ready(Path(str(marker) + "-revoke"))
            assert api_request(port, "/api/admin/accounts/owner/revoke", admin, method="POST")["revoked"]
            deadline = time.monotonic() + 8
            try:
                while True:
                    opcode, data = recv_frame(sock, deadline)
                    if opcode == 8:
                        break
                    if opcode == 9:
                        send_control(sock, 10, data)
                    else:
                        # A bounded terminal event may already have been
                        # queued before revocation; never command output.
                        assert opcode == 1 and json.loads(data)["type"] == "tool_execution_result"
            except (EOFError, ConnectionResetError):
                pass
            expect_http_error(401, lambda: chat_ticket(port, owner))
            print("PASS: SSH stop, disconnect, route change and credential revocation", flush=True)
    with provider.mutex:
        assert provider.requests[offset:] == expected, provider.requests[offset:]
    print("PASS: SSH opt-in=" + str(enabled) + "; exact provider prompts only", flush=True)


def main():
    assert os.environ.get("WINKTERM_SSH_E2E") == "1", "Requires disposable CI OpenSSH fixture"
    binary = os.path.abspath(sys.argv[1])
    marker = Path("/tmp/winkterm-ai-ssh-" + secrets.token_hex(16))
    # Only generated hexadecimal fixture names, never user/model supplied text.
    COMMANDS.update({
        "ssh-once": f"umask 022; printf x >> {marker}; printf ssh-private-out; printf ssh-private-err >&2; exit 7",
        "ssh-clean": f"rm -f -- {marker}",
    })
    for name in ("stop", "disconnect", "route", "revoke"):
        path = str(marker) + "-" + name
        COMMANDS["ssh-" + name] = f"umask 022; printf ready > {path}; sleep 8; rm -f -- {path}"
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    provider = Provider("ask-fixture")
    thread = threading.Thread(target=provider.serve_forever, daemon=True)
    thread.start()
    try:
        with tempfile.TemporaryDirectory(prefix="winkterm-ai-ssh-") as directory:
            exercise(binary, Path(directory), port, provider, False, marker)
            exercise(binary, Path(directory), port, provider, True, marker)
    finally:
        provider.shutdown()
        provider.server_close()
        thread.join(timeout=2)


if __name__ == "__main__":
    main()
