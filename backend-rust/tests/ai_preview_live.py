"""Real Rust WebSocket preview routing with two disposable loopback providers.
A disposable local PTY tests target binding; no proposed command is executed.
"""
import contextlib
import http.server
import json
import os
from pathlib import Path
import secrets
import socket
import sys
import tempfile
import threading

from ai_vault_live import backend
from ws_live import issue, upgrade, verify_frame_encoder
from chat_live import api_request, chat_ticket, connect, event, hello, send, expect_http_error


class Provider(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, model):
        self.model = model
        self.requests = []
        self.mutex = threading.Lock()
        self.slow_entered = threading.Event()
        self.slow_release = threading.Event()
        super().__init__(("127.0.0.1", 0), Handler)


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        try:
            assert self.path == "/v1/chat/completions"
            assert not self.headers.get("Authorization")
            length = int(self.headers["Content-Length"])
            assert 0 < length < 65536
            body = json.loads(self.rfile.read(length))
            assert body["model"] == self.server.model and body["stream"] is False
            assert body["parallel_tool_calls"] is False
            assert body["tool_choice"] == "auto"
            assert len(body["tools"]) == 1
            assert body["tools"][0]["function"]["name"] == "terminal_exec"
            assert len(body["messages"]) == 1 and body["messages"][0]["role"] == "user"
            prompt = body["messages"][0]["content"]
        except (AssertionError, KeyError, ValueError, TypeError):
            self.send_error(400)
            return
        with self.server.mutex:
            self.server.requests.append(prompt)
        if prompt == "slow-preview":
            self.server.slow_entered.set()
            self.server.slow_release.wait(10)
        if prompt == "plain-preview":
            choice = {"index": 0, "finish_reason": "stop",
                      "message": {"role": "assistant", "content": "No command needed."}}
        else:
            choice = {"index": 0, "finish_reason": "tool_calls", "message": {
                "role": "assistant", "content": None, "tool_calls": [{
                    "id": "call_fixture", "type": "function",
                    "function": {"name": "terminal_exec", "arguments": json.dumps({"command": "pwd"})}
                }]
            }}
        data = json.dumps({"choices": [choice]}).encode()
        try:
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass


def exercise(binary, directory, port, craft, ask):
    admin, operator, viewer = [secrets.token_hex(32) for _ in range(3)]
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("WINKTERM_")}
    env.update({
        "WINKTERM_BIND": f"127.0.0.1:{port}",
        "WINKTERM_DB_PATH": str(directory / "preview.sqlite3"),
        "WINKTERM_RBAC_USERS_JSON": json.dumps([
            {"id": "admin", "role": "admin", "token": admin},
            {"id": "operator", "role": "operator", "token": operator},
            {"id": "viewer", "role": "viewer", "token": viewer},
        ]),
        "WINKTERM_AI_PROFILES_JSON": json.dumps([
            {"provider": "openai", "model": "fixture", "default": True,
             "base_url": f"http://127.0.0.1:{craft.server_port}/v1"},
            {"provider": "openai", "model": "ask-fixture",
             "base_url": f"http://127.0.0.1:{ask.server_port}/v1"},
        ]),
    })

    def route(mode, model, policy):
        assert api_request(port, "/api/ai/routes/" + mode, admin,
                           {"mode": mode, "provider": "openai", "model": model,
                            "approval": policy}, method="PUT")["saved"]

    def preview(sock, mode, prompt):
        send(sock, type="preview_tool", mode=mode, conv_id=prompt, content=prompt)

    def start(sock, mode, prompt, model):
        preview(sock, mode, prompt)
        assert event(sock) == {"type": "tool_preview_start", "mode": mode, "conv_id": prompt,
                               "provider": "openai", "model": model}

    with backend(binary, env, port):
        expect_http_error(403, lambda: chat_ticket(port, viewer))
        status, sock = connect(port, chat_ticket(port, operator))
        assert status == 101
        with contextlib.closing(sock):
            hello(sock)
            preview(sock, "ask", "must-not-send")
            assert event(sock) == {"type": "error", "message": "AI task requires an explicit model route"}
            for policy in ["deny", "read_only"]:
                route("ask", "ask-fixture", policy)
                preview(sock, "ask", "must-not-send")
                assert event(sock) == {"type": "error", "message": "Tool preview requires ask policy"}
            route("ask", "missing", "ask")
            preview(sock, "ask", "must-not-send")
            assert event(sock) == {"type": "error", "message": "Configured AI route model unavailable"}
            route("ask", "ask-fixture", "ask")
            route("craft", "fixture", "ask")
            start(sock, "ask", "ask-preview", "ask-fixture")
            assert event(sock) == {"type": "tool_preview", "mode": "ask",
                                   "conv_id": "ask-preview", "command": "pwd"}
            start(sock, "craft", "plain-preview", "fixture")
            assert event(sock) == {"type": "tool_preview_text", "mode": "craft",
                                   "conv_id": "plain-preview", "content": "No command needed."}
            start(sock, "ask", "slow-preview", "ask-fixture")
            assert ask.slow_entered.wait(5)
            send(sock, type="stop")
            assert event(sock) == {"type": "stopped"}
            ask.slow_release.set()
            start(sock, "craft", "after-stop", "fixture")
            assert event(sock) == {"type": "tool_preview", "mode": "craft",
                                   "conv_id": "after-stop", "command": "pwd"}
            send(sock, type="tool_decision", approved=True)
            assert event(sock)["type"] == "error"
            send(sock, type="switch_mode", mode="ask")
            assert event(sock)["type"] == "error"
        # Targeted proposals must use existing live handles, not spawn shells.
        target = {"type": "local", "session_id": "approval-fixture"}
        status, operator_sock = connect(port, chat_ticket(port, operator))
        assert status == 101
        with contextlib.closing(operator_sock):
            hello(operator_sock)
            send(operator_sock, type="preview_tool", mode="ask", conv_id="denied-target",
                 content="must-not-send", target=target)
            assert event(operator_sock) == {"type":"error","message":"Terminal target unavailable"}
        status, admin_sock = connect(port, chat_ticket(port, admin))
        assert status == 101
        with contextlib.closing(admin_sock):
            hello(admin_sock)
            send(admin_sock, type="preview_tool", mode="ask", conv_id="missing-target",
                 content="must-not-send", target=target)
            assert event(admin_sock) == {"type":"error","message":"Terminal target unavailable"}
            assert not api_request(port, "/api/sessions", admin)["sessions"]
            status, terminal = upgrade(port, issue(port, admin, target["session_id"]), target["session_id"])
            assert status == 101

            def bound(prompt, scope=None):
                request = dict(type="preview_tool", mode="ask", conv_id=prompt, content=prompt, target=target)
                if scope is not None:
                    request["scope"] = scope
                send(admin_sock, **request)
                assert event(admin_sock)["type"] == "tool_preview_start"
                notice = event(admin_sock)
                assert notice["type"] == "tool_approval"
                assert notice["command"] == "pwd" and notice["target"] == target
                assert notice["terminal_id"] == target["session_id"] and notice["expires_in_seconds"] == 60
                assert notice["scope"] == (scope or "preview_only")
                assert notice["execution_available"] is False
                assert "execution_cwd" not in notice, "Default-off policy must not advertise a directory"
                return notice["approval_id"]

            def decide(approval_id, approved, expected, scope=None):
                request = dict(type="tool_decision", approval_id=approval_id, approved=approved)
                if scope is not None:
                    request["scope"] = scope
                send(admin_sock, **request)
                assert event(admin_sock) == {"type":"tool_approval_result","approval_id":approval_id,"status":expected}

            with contextlib.closing(terminal):
                first = bound("bound-approve")
                decide(first, True, "approved_not_executed")
                send(admin_sock, type="tool_decision", approval_id=first, approved=True)
                assert event(admin_sock)["type"] == "error"
                decide(bound("bound-deny"), False, "denied")
                # Old clients cannot approve a new execution scope, nor
                # upgrade an existing preview-only approval.
                decide(bound("scope-missing", "independent_local"), True, "invalidated")
                decide(bound("scope-upgrade"), True, "invalidated", "independent_local")
                decide(bound("scope-exact", "independent_local"), True,
                       "approved_not_executed", "independent_local")
                for invalid in [None, {"type": "ssh", "session_id": "a", "connection_id": "b"}]:
                    request = dict(type="preview_tool", mode="ask", conv_id="invalid-scope",
                                   content="must-not-send", scope="independent_local")
                    if invalid is not None:
                        request["target"] = invalid
                    send(admin_sock, **request)
                    assert event(admin_sock)["type"] == "error"
                changed = bound("bound-route")
                route("ask", "ask-fixture", "deny")
                decide(changed, True, "invalidated")
                route("ask", "ask-fixture", "ask")
                cancelled = bound("bound-cancel")
                send(admin_sock, type="stop")
                assert event(admin_sock) == {"type":"tool_approval_result","approval_id":cancelled,"status":"cancelled"}
                replaced = bound("bound-replace")
                assert api_request(port, "/api/sessions/" + target["session_id"], admin, method="DELETE")["ok"]
                status, replacement = upgrade(port, issue(port, admin, target["session_id"]), target["session_id"])
                assert status == 101
                with contextlib.closing(replacement):
                    decide(replaced, True, "invalidated")
                    assert api_request(port, "/api/sessions/" + target["session_id"], admin, method="DELETE")["ok"]
    with craft.mutex:
        assert craft.requests == ["plain-preview", "after-stop"]
    with ask.mutex:
        assert ask.requests == ["ask-preview", "slow-preview", "bound-approve", "bound-deny",
                                "scope-missing", "scope-upgrade", "scope-exact",
                                "bound-route", "bound-cancel", "bound-replace"]
    print("PASS: preview routing, cancellation, local binding, denial, replay and replaced target rejection", flush=True)


def exercise_enabled(binary, directory, port, ask):
    import base64
    admin = secrets.token_hex(32)
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("WINKTERM_")}
    cwd = directory / "execution"
    cwd.mkdir()
    env.update({
        "WINKTERM_BIND": f"127.0.0.1:{port}",
        "WINKTERM_DB_PATH": str(directory / "enabled.sqlite3"),
        "WINKTERM_RBAC_USERS_JSON": json.dumps([{"id":"admin","role":"admin","token":admin}]),
        "WINKTERM_AI_PROFILES_JSON": json.dumps([{
            "provider":"openai","model":"ask-fixture","default":True,
            "base_url":f"http://127.0.0.1:{ask.server_port}/v1"}]),
        "WINKTERM_AI_LOCAL_EXEC_CWD": str(cwd),
    })
    target = {"type":"local","session_id":"enabled-fixture"}
    with backend(binary, env, port):
        assert api_request(port, "/api/ai/routes/ask", admin,
                           {"mode":"ask","provider":"openai","model":"ask-fixture","approval":"ask"},
                           method="PUT")["saved"]
        status, terminal = upgrade(port, issue(port, admin, target["session_id"]), target["session_id"])
        assert status == 101
        status, sock = connect(port, chat_ticket(port, admin))
        assert status == 101
        with contextlib.closing(terminal), contextlib.closing(sock):
            hello(sock, model="ask-fixture")
            send(sock, type="preview_tool", mode="ask", conv_id="enabled-pwd",
                 content="enabled-pwd", target=target, scope="independent_local")
            assert event(sock)["type"] == "tool_preview_start"
            notice = event(sock)
            assert notice["type"] == "tool_approval" and notice["command"] == "pwd"
            assert notice["execution_available"] is True and notice["execution_cwd"] == str(cwd)
            approval_id = notice["approval_id"]
            send(sock, type="tool_decision", approval_id=approval_id, approved=True, scope="independent_local")
            assert event(sock) == {"type":"tool_approval_result","approval_id":approval_id,"status":"execution_started"}
            for stream in ["stdout", "stderr"]:
                output = event(sock)
                assert output["type"] == "tool_execution_output" and output["approval_id"] == approval_id
                assert output["stream"] == stream and output["encoding"] == "base64"
                decoded = base64.b64decode(output["data"], validate=True)
                expected = (str(cwd.resolve()) + "\n").encode() if stream == "stdout" else b""
                assert decoded == expected, (stream, decoded)
            assert event(sock) == {"type":"tool_execution_result","approval_id":approval_id,
                                  "status":"completed","exit_code":0}
            send(sock, type="tool_decision", approval_id=approval_id, approved=True, scope="independent_local")
            assert event(sock)["type"] == "error"
            assert api_request(port, "/api/sessions/" + target["session_id"], admin, method="DELETE")["ok"]
    with ask.mutex:
        assert ask.requests[-1:] == ["enabled-pwd"]
        assert ask.requests.count("enabled-pwd") == 1
    print("PASS: explicitly enabled local dispatch and socket-only output", flush=True)


def main():
    verify_frame_encoder()
    binary = os.path.abspath(sys.argv[1])
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    craft, ask = Provider("fixture"), Provider("ask-fixture")
    threads = [threading.Thread(target=p.serve_forever, daemon=True) for p in (craft, ask)]
    for thread in threads:
        thread.start()
    try:
        with tempfile.TemporaryDirectory(prefix="winkterm-tool-preview-") as directory:
            exercise(binary, Path(directory), port, craft, ask)
            exercise_enabled(binary, Path(directory), port, ask)
    finally:
        for provider in (craft, ask):
            provider.slow_release.set()
            provider.shutdown()
            provider.server_close()
        for thread in threads:
            thread.join(timeout=2)


if __name__ == "__main__":
    main()
