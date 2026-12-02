"""Real Rust WebSocket preview routing with two disposable loopback providers.
No terminal is created, no command executed and no external AI request made.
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
    with craft.mutex:
        assert craft.requests == ["plain-preview", "after-stop"]
    with ask.mutex:
        assert ask.requests == ["ask-preview", "slow-preview"]
    print("PASS: explicit Craft/Ask routes, policy denial, cancellation and inert preview", flush=True)


def main():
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
    finally:
        for provider in (craft, ask):
            provider.slow_release.set()
            provider.shutdown()
            provider.server_close()
        for thread in threads:
            thread.join(timeout=2)


if __name__ == "__main__":
    main()
