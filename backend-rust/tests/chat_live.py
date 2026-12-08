"""Loopback-only real Rust chat WebSocket + mock OpenAI-compatible HTTP E2E.
No internet, third-party Python dependency, real API key or paid inference.
"""
import contextlib
import http.server
import json
import os
import secrets
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error

from ws_live import http as api_request, issue, upgrade, recv_frame, send_control, send_frame


def expect_http_error(status, call):
    try:
        call()
    except urllib.error.HTTPError as error:
        assert error.code == status, (error.code, status)
    else:
        raise AssertionError(f"Expected HTTP {status}")


def chat_ticket(port, token):
    return api_request(port, "/api/auth/ws-ticket", token, {
        "session_id": "chat", "terminal_type": "chat",
    })["ticket"]


def connect(port, ticket, origin=None):
    kwargs = {"path": f"/ws/chat?ticket={ticket}"}
    if origin is not None:
        kwargs["origin"] = origin
    return upgrade(port, ticket, **kwargs)


def send(sock, **message):
    send_frame(sock, 1, json.dumps(message, ensure_ascii=False).encode("utf-8"))


def event(sock, timeout=10):
    deadline = time.monotonic() + timeout
    while True:
        opcode, payload = recv_frame(sock, deadline)
        if opcode == 9:
            send_control(sock, 10, payload)
        elif opcode == 1:
            return json.loads(payload)
        else:
            raise AssertionError(f"Unexpected WebSocket opcode {opcode}")


def hello(sock, model="fixture"):
    mode_event = event(sock)
    assert mode_event == {"type": "mode_changed", "mode": "chat"}, mode_event
    model_event = event(sock)
    assert model_event == {"type": "model_changed", "model": model}, model_event


def start(sock, conv, prompt):
    send(sock, type="chat", conv_id=conv, content=prompt)
    assert event(sock) == {"type": "start", "conv_id": conv}


def complete(sock, conv, prompt, title=None):
    start(sock, conv, prompt)
    assert event(sock) == {"type": "thinking", "content": "思考"}
    assert event(sock) == {"type": "token", "content": "你好"}
    assert event(sock) == {"type": "usage", "conv_id": conv,
                          "input_tokens": 2, "output_tokens": 3}
    assert event(sock) == {"type": "conversation_title", "conv_id": conv,
                           "title": prompt if title is None else title}
    assert event(sock) == {"type": "end", "content": "你好"}


class Provider(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, key, model="fixture"):
        self.key = key
        self.model = model
        self.release_slow = threading.Event()
        self.title_started = threading.Event()
        self.release_title = threading.Event()
        self.requests = []
        self.mutex = threading.Lock()
        super().__init__(("127.0.0.1", 0), Handler)


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def packet(self, value):
        payload = "data: " + json.dumps(value, ensure_ascii=False) + "\r\n\r\n"
        # Exercise split UTF-8/CRLF at the transport boundary.
        for offset in range(0, len(payload.encode()), 5):
            self.wfile.write(payload.encode()[offset:offset + 5])
            self.wfile.flush()

    def choice(self, delta, finish=None):
        self.packet({"choices": [{"index": 0, "delta": delta, "finish_reason": finish}]})

    def do_POST(self):
        if self.path != "/v1/chat/completions" or self.headers.get("Authorization") != "Bearer " + self.server.key:
            self.send_error(403)
            return
        try:
            length = int(self.headers["Content-Length"])
            assert 0 < length <= 65536
            body = json.loads(self.rfile.read(length))
            assert body["model"] == self.server.model
            messages = body["messages"]
            prompt = messages[-1]["content"]
            if prompt.startswith("Suggest a short conversation title"):
                prefix, _, payload = prompt.partition("\n")
                assert "untrusted data" in prefix
                expected = "normal" if os.environ.get("E2E_BROWSER_TOOLS") == "1" else "after-delete"
                material = json.loads(payload)
                assert material in ({"message": expected}, {"message": "profile-default"}, {"message": "routing-rotated"})
                assert body["stream"] is True and len(messages) == 1
                with self.server.mutex:
                    self.server.requests.append("title-fixture")
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Connection", "close")
                self.end_headers()
                try:
                    if material in ({"message": "profile-default"}, {"message": "routing-rotated"}):
                        self.server.title_started.set()
                        assert self.server.release_title.wait(timeout=10), "Title fixture release timed out"
                    self.choice({"content": "Suggested title"})
                    self.choice({}, "stop")
                    self.wfile.write(b"data: [DONE]\r\n\r\n")
                    self.wfile.flush()
                except (BrokenPipeError, ConnectionResetError):
                    pass
                return
            if prompt.startswith("Review the provided material"):
                prefix, _, payload = prompt.partition("\n")
                assert "untrusted data" in prefix
                review_data = json.loads(payload)
                assert review_data in ({"question":"Review this","material":"fixture review material"},
                                       {"question":"Review slow","material":"fixture review material"})
                assert body["stream"] is True and len(messages) == 1
                assert set(body) == {"model","messages","stream"}
                with self.server.mutex:
                    self.server.requests.append("review-fixture")
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Connection", "close")
                self.end_headers()
                try:
                    if review_data["question"] == "Review slow":
                        self.choice({"content":"partial"})
                        time.sleep(2)
                        self.choice({"content":" STALE review"})
                    else:
                        self.choice({"reasoning_content":"private reasoning"})
                        self.choice({"content":"Review complete"})
                    self.choice({}, "stop")
                    self.wfile.write(b"data: [DONE]\r\n\r\n")
                    self.wfile.flush()
                except (BrokenPipeError, ConnectionResetError):
                    pass
                return
            # Browser-only fixed synthetic tool proposal; no user text is executed.
            if os.environ.get("E2E_BROWSER_TOOLS") == "1":
                if body["stream"] is False:
                    assert prompt == "browser-fixture-command"
                    assert messages == [{"role": "user", "content": prompt}]
                    assert body["tools"][0]["function"]["name"] == "terminal_exec"
                    command = "printf 'private-stdout'; printf 'bad private-stderr' >&2; exit 7"
                    response = {"choices":[{"index":0,"finish_reason":"tool_calls","message":{
                        "role":"assistant","content":None,"tool_calls":[{
                            "id":"browser-fixture","type":"function","function":{
                                "name":"terminal_exec","arguments":json.dumps({"command":command})}}]}}]}
                    data = json.dumps(response).encode()
                    self.send_response(200)
                    self.send_header("Content-Type", "application/json")
                    self.send_header("Content-Length", str(len(data)))
                    self.end_headers()
                    self.wfile.write(data)
                    return
                if "\n" in prompt and "What failed?" in prompt:
                    # Only the exact selected data may be sent to the fixture.
                    prefix, _, payload = prompt.partition("\n")
                    assert "untrusted data" in prefix
                    assert json.loads(payload) == {"question":"What failed?","exit_code":7,"stdout":None,"stderr":"bad"}
                    assert set(body) == {"model","messages","stream"}
                    assert body["stream"] is True and len(messages) == 1
                    self.send_response(200)
                    self.send_header("Content-Type", "text/event-stream")
                    self.send_header("Connection", "close")
                    self.end_headers()
                    self.choice({"content":"Selected output analyzed"})
                    self.choice({}, "stop")
                    self.wfile.write(b"data: [DONE]\r\n\r\n")
                    self.wfile.flush()
                    return
            assert body["stream"] is True
            expected = [{"role": "user", "content": prompt}]
            if prompt in ("followup", "reconnect"):
                initial = "normal" if prompt == "followup" else "after-delete"
                expected = [{"role": "user", "content": initial},
                            {"role": "assistant", "content": "你好"}] + expected
            assert messages == expected, "Unexpected model conversation context"
        except (ValueError, KeyError, AssertionError, TypeError):
            self.send_error(400)
            return
        with self.server.mutex:
            self.server.requests.append(prompt)
        if prompt == "reject":
            self.send_error(502, "fixture-private-error")
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        try:
            if prompt.startswith("slow"):
                self.choice({"content": "first"})
                self.server.release_slow.wait(15)
                self.choice({"content": "STALE"})
                self.choice({}, "stop")
            elif prompt == "broken":
                self.choice({"content": "partial"})
                return
            else:
                self.choice({"reasoning_content": "思考"})
                self.choice({"content": "你好"})
                self.choice({}, "stop")
                self.packet({"choices": [], "usage": {"prompt_tokens": 2, "completion_tokens": 3}})
            self.wfile.write(b"data: [DONE]\r\n\r\n")
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError):
            # Cancellation closes the local HTTP body. A provider need not
            # stop its own inference immediately.
            pass


def exercise(port, provider, admin, operator, viewer):
    expect_http_error(401, lambda: chat_ticket(port, None))
    expect_http_error(403, lambda: chat_ticket(port, viewer))
    assert connect(port, "missing")[0] == 401
    assert connect(port, issue(port, admin))[0] == 401
    ticket = chat_ticket(port, operator)
    assert connect(port, ticket, "https://invalid.example")[0] == 403
    status, sock = connect(port, ticket)
    assert status == 101
    with contextlib.closing(sock):
        assert connect(port, ticket)[0] == 401
        hello(sock)
        complete(sock, "one", "normal")
        complete(sock, "one", "followup", title="normal")
        complete(sock, "other", "isolated")
        send(sock, type="delete_conv", conv_id="one")
        complete(sock, "one", "after-delete")
        print("PASS: authenticated chat, SSE events, multi-turn context, conversation isolation and deletion", flush=True)

        start(sock, "broken", "broken")
        assert event(sock) == {"type": "token", "content": "partial"}
        assert event(sock) == {"type": "error", "message": "Model stream ended before completion"}
        complete(sock, "broken", "after-broken")
        start(sock, "reject", "reject")
        assert event(sock) == {"type": "error", "message": "Model provider rejected request"}
        print("PASS: incomplete stream and provider error are not successful completions", flush=True)

        provider.release_slow.clear()
        start(sock, "old", "slow-stop")
        assert event(sock) == {"type": "token", "content": "first"}
        send(sock, type="stop")
        assert event(sock) == {"type": "stopped"}
        provider.release_slow.set()
        complete(sock, "old", "fresh")
        print("PASS: stop and subsequent generation, no stale tokens", flush=True)

        # A fresh socket for the same identity must see the durable turn.
        status, second = connect(port, chat_ticket(port, operator))
        assert status == 101
        with contextlib.closing(second):
            hello(second)
            complete(second, "one", "reconnect", title="after-delete")
        print("PASS: persisted context restored on another socket", flush=True)
        base = "/api/chat/conversations"
        expect_http_error(401, lambda: api_request(port, base))
        expect_http_error(403, lambda: api_request(port, base, viewer))
        assert api_request(port, base, admin)["conversations"] == []
        expect_http_error(404, lambda: api_request(port, base + "/one", admin))
        expect_http_error(404, lambda: api_request(port, base + "/one/title", admin, {"title": "wrong", "expected_title": "after-delete"}))
        assert api_request(port, base + "/one/title", operator, {"title": "測試歷史", "expected_title": "after-delete"})["success"]
        expect_http_error(409, lambda: api_request(port, base + "/one/title", operator, {"title": "stale", "expected_title": "after-delete"}))
        expect_http_error(400, lambda: api_request(port, base + "/one/title", operator, {"title": "x" * 257, "expected_title": "測試歷史"}))
        conversation = api_request(port, base + "/one", operator)["conversation"]
        assert conversation["title"] == "測試歷史"
        suggestion = base + "/one/suggest-title"
        expect_http_error(401, lambda: api_request(port, suggestion, None, {"consent": True}))
        expect_http_error(403, lambda: api_request(port, suggestion, viewer, {"consent": True}))
        expect_http_error(404, lambda: api_request(port, suggestion, admin, {"consent": True}))
        expect_http_error(400, lambda: api_request(port, suggestion, operator, {"consent": False}))
        assert api_request(port, suggestion, operator, {"consent": True}) == {"title": "Suggested title"}
        assert api_request(port, base + "/one", operator)["conversation"] == conversation
        assert [m["content"] for m in conversation["messages"]] == ["after-delete", "你好", "reconnect", "你好"]
        assert api_request(port, base + "/one", admin, method="DELETE")["success"]
        assert api_request(port, base + "/one", operator)["conversation"] == conversation
        assert any(c == conversation for c in api_request(port, base, operator)["conversations"])
        print("PASS: owner-scoped chat history REST list/read/title/delete", flush=True)

        provider.release_slow.clear()
        start(sock, "revoked", "slow-revoke")
        assert event(sock) == {"type": "token", "content": "first"}
        pending = chat_ticket(port, operator)
        result = api_request(port, "/api/admin/accounts/operator/revoke", admin, method="POST")
        assert result["revoked"]
        deadline = time.monotonic() + 8
        try:
            while True:
                opcode, payload = recv_frame(sock, deadline)
                if opcode == 8:
                    break
                if opcode == 9:
                    send_control(sock, 10, payload)
                else:
                    raise AssertionError("Revoked socket emitted unexpected data")
        except (EOFError, ConnectionResetError):
            pass
        provider.release_slow.set()
        assert connect(port, pending)[0] == 401
        expect_http_error(401, lambda: chat_ticket(port, operator))
        print("PASS: revoke disconnects active chat and denies pending ticket", flush=True)
    # A different live identity can still use the provider after revocation.
    status, sock = connect(port, chat_ticket(port, admin))
    assert status == 101
    with contextlib.closing(sock):
        hello(sock)
        complete(sock, "one", "after-revoke")
    assert api_request(port, "/api/chat/conversations/one/title", admin, {"title": "restart fixture", "expected_title": "after-revoke"})["success"]
    with provider.mutex:
        assert provider.requests == ["normal", "followup", "isolated", "after-delete", "broken", "after-broken", "reject", "slow-stop", "fresh", "reconnect", "title-fixture", "slow-revoke", "after-revoke"]


def verify_restart(binary, env, port, admin, operator):
    # Use the same actual SQLite file and credentials, not an in-memory copy.
    with subprocess.Popen([binary], env=env, stdin=subprocess.DEVNULL,
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as server:
        try:
            deadline = time.monotonic() + 15
            while True:
                assert server.poll() is None, "Restarted backend exited"
                try:
                    assert api_request(port, "/health")["engine"] == "rust"
                    break
                except (OSError, urllib.error.URLError):
                    if time.monotonic() >= deadline:
                        raise
                    time.sleep(0.1)
            base = "/api/chat/conversations"
            conversation = api_request(port, base + "/one", admin)["conversation"]
            assert conversation["title"] == "restart fixture"
            assert [m["content"] for m in conversation["messages"]] == ["after-revoke", "你好"]
            assert api_request(port, base, admin)["conversations"] == [conversation]
            expect_http_error(401, lambda: api_request(port, base, operator))
            assert api_request(port, base + "/one", admin, method="DELETE")["success"]
            assert api_request(port, base, admin)["conversations"] == []
            print("PASS: actual backend restart preserves chat history/title and revoked-account denial", flush=True)
        finally:
            if server.poll() is None:
                server.terminate()
                try:
                    server.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    server.kill()
                    server.wait()


def verify_profiles(binary, env, port, admin, operator, viewer, provider, provider_key):
    alt_key = secrets.token_hex(32)
    alternate = Provider(alt_key, "fixture-alt")
    thread = threading.Thread(target=alternate.serve_forever, daemon=True)
    thread.start()
    env = env.copy()
    env["WINKTERM_DB_PATH"] += ".profiles"
    for key in ("WINKTERM_AI_BASE_URL", "WINKTERM_AI_MODEL", "WINKTERM_AI_API_KEY"):
        env.pop(key)
    env["WINKTERM_AI_KEY_PRIMARY"] = provider_key
    vault_id = "11111111-1111-4111-8111-111111111111"
    keyfile = env["WINKTERM_DB_PATH"] + ".key"
    with os.fdopen(os.open(keyfile, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "wb") as output:
        output.write(secrets.token_bytes(32))
    env["WINKTERM_VAULT_KEY_FILE"] = keyfile
    env["WINKTERM_AI_PROFILES_JSON"] = json.dumps([
        {"provider":"openai","model":"fixture","default":True,
         "base_url":f"http://127.0.0.1:{provider.server_port}/v1","api_key_env":"WINKTERM_AI_KEY_PRIMARY"},
        {"provider":"openai","model":"fixture-alt",
         "base_url":f"http://127.0.0.1:{alternate.server_port}/v1","api_key_vault_id":vault_id},
    ])
    try:
        with subprocess.Popen([binary], env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as server:
            try:
                deadline = time.monotonic() + 15
                while True:
                    assert server.poll() is None, "Profile backend exited"
                    try:
                        assert api_request(port, "/health")["engine"] == "rust"
                        break
                    except (OSError, urllib.error.URLError):
                        if time.monotonic() >= deadline:
                            raise
                        time.sleep(0.1)
                expect_http_error(401, lambda: api_request(port, "/api/ai/models"))
                inventory = api_request(port, "/api/ai/models", admin)
                assert inventory == api_request(port, "/api/ai/models", viewer)
                assert inventory["enabled"] is True
                assert inventory["models"] == [
                    {"provider":"openai","model":"fixture","is_default":True},
                    {"provider":"openai","model":"fixture-alt","is_default":False},
                ]
                def chat_route():
                    return next(r for r in api_request(port, "/api/ai/models", operator)["routes"] if r["mode"] == "chat")
                assert chat_route()["status"] == "default"
                assert chat_route()["effective"] == {"provider":"openai","model":"fixture"}
                assert {r["mode"] for r in inventory["routes"] if r["implemented"]} == {"chat", "craft", "ask", "reviewer"}
                assert all(r["status"] == "unconfigured"
                           for r in inventory["routes"] if r["mode"] != "chat")
                encoded = json.dumps(inventory)
                assert all(secret not in encoded for secret in (provider_key, alt_key, "127.0.0.1", "WINKTERM_AI_KEY_"))
                expect_http_error(403, lambda: api_request(port, "/api/ai/routes/chat", operator, method="DELETE"))
                expect_http_error(400, lambda: api_request(port, "/api/ai/routes/unknown", admin, method="DELETE"))
                keys_path = "/api/ai/keys"
                key_path = keys_path + "/" + vault_id
                expect_http_error(401, lambda: api_request(port, keys_path))
                expect_http_error(403, lambda: api_request(port, keys_path, viewer))
                expect_http_error(403, lambda: api_request(port, key_path, operator, {"api_key":alt_key}, method="PUT"))
                assert api_request(port, keys_path, admin)["keys"] == [
                    {"id":vault_id,"provider":"openai","model":"fixture-alt","status":"missing"}
                ]
                expect_http_error(404, lambda: api_request(port, keys_path + "/22222222-2222-4222-8222-222222222222",
                    admin, {"api_key":alt_key}, method="PUT"))
                expect_http_error(400, lambda: api_request(port, key_path, admin, {"api_key":"bad key"}, method="PUT"))
                status, sock = connect(port, chat_ticket(port, admin))
                assert status == 101
                with contextlib.closing(sock):
                    hello(sock)
                    complete(sock, "default", "profile-default")
                    path = "/api/ai/routes/chat"
                    route = {"mode":"chat","provider":"openai","model":"missing","approval":"deny"}
                    conversation_path = "/api/chat/conversations/default"
                    before_title = api_request(port, conversation_path, admin)
                    title_result = []
                    def request_delayed_title():
                        try:
                            api_request(port, conversation_path + "/suggest-title", admin, {"consent": True})
                            title_result.append("unexpected success")
                        except urllib.error.HTTPError as error:
                            title_result.append(error.code)
                        except Exception as error:
                            title_result.append(type(error).__name__)
                    title_thread = threading.Thread(target=request_delayed_title, daemon=True)
                    title_thread.start()
                    try:
                        assert provider.title_started.wait(timeout=5), "Provider did not receive title request"
                        assert api_request(port, path, admin, route, method="PUT")["saved"]
                        title_thread.join(timeout=6)
                        assert not title_thread.is_alive(), "Route change did not cancel title inference"
                        assert title_result == [502], title_result
                        assert api_request(port, conversation_path, admin) == before_title
                    finally:
                        provider.release_title.set()
                        title_thread.join(timeout=5)
                    print("PASS: in-flight title inference rejects changed Chat route", flush=True)
                    assert chat_route()["status"] == "unavailable"
                    assert chat_route()["effective"] is None
                    send(sock, type="chat", conv_id="missing", content="must-not-send")
                    assert event(sock) == {"type":"error","message":"Configured AI route model unavailable"}
                    route["model"] = "fixture-alt"
                    assert api_request(port, path, admin, route, method="PUT")["saved"]
                    assert chat_route()["status"] == "configured"
                    assert chat_route()["effective"] == {"provider":"openai","model":"fixture-alt"}
                    send(sock, type="chat", conv_id="missing-key", content="must-not-send")
                    assert event(sock) == {"type":"model_changed","model":"fixture-alt"}
                    assert event(sock) == {"type":"error","message":"AI credential unavailable"}
                    assert api_request(port, key_path, admin, {"api_key":alt_key}, method="PUT") == {"success":True}
                    assert api_request(port, keys_path, admin)["keys"] == [
                        {"id":vault_id,"provider":"openai","model":"fixture-alt","status":"stored"}
                    ]
                    review_path = "/api/ai/reviewer"
                    review_input = {"provider":"openai","model":"fixture-alt","revision":inventory["reviewer_revision"],"question":"Review this",
                                    "material":"fixture review material","consent":True}
                    expect_http_error(401, lambda: api_request(port, review_path, None, review_input))
                    expect_http_error(403, lambda: api_request(port, review_path, viewer, review_input))
                    expect_http_error(502, lambda: api_request(port, review_path, operator, review_input))
                    review_route = {"mode":"reviewer","provider":"openai","model":"fixture-alt","approval":"deny"}
                    api_request(port, "/api/ai/routes/reviewer", admin, review_route, method="PUT")
                    expect_http_error(502, lambda: api_request(port, review_path, operator, review_input))
                    review_route["approval"] = "read_only"
                    api_request(port, "/api/ai/routes/reviewer", admin, review_route, method="PUT")
                    expect_http_error(400, lambda: api_request(port, review_path, operator, dict(review_input, consent=False)))
                    expect_http_error(502, lambda: api_request(port, review_path, operator, dict(review_input, model="fixture")))
                    expect_http_error(502, lambda: api_request(port, review_path, operator, dict(review_input, revision="11111111-1111-4111-8111-111111111111:1")))
                    before_review = api_request(port, "/api/chat/conversations", operator)
                    assert api_request(port, review_path, operator, review_input) == {"content":"Review complete"}
                    assert api_request(port, "/api/chat/conversations", operator) == before_review
                    send(sock, type="chat", conv_id="alt", content="profile-alt")
                    assert event(sock) == {"type":"start","conv_id":"alt"}
                    assert event(sock) == {"type":"thinking","content":"思考"}
                    assert event(sock) == {"type":"token","content":"你好"}
                    assert event(sock) == {"type":"usage","conv_id":"alt","input_tokens":2,"output_tokens":3}
                    assert event(sock) == {"type":"conversation_title","conv_id":"alt","title":"profile-alt"}
                    assert event(sock) == {"type":"end","content":"你好"}
                    expect_http_error(403, lambda: api_request(port, key_path, operator, method="DELETE"))
                    assert api_request(port, key_path, admin, method="DELETE") == {"success":True}
                    send(sock, type="chat", conv_id="deleted-key", content="must-not-send")
                    assert event(sock) == {"type":"error","message":"AI credential unavailable"}
                    assert api_request(port, path, admin, method="DELETE")["success"]
                    assert api_request(port, path, admin, method="DELETE")["success"]
                    assert chat_route()["status"] == "default"
                    assert chat_route()["configured"] is None
                    send(sock, type="chat", conv_id="again", content="profile-again")
                    assert event(sock) == {"type":"model_changed","model":"fixture"}
                    assert event(sock) == {"type":"start","conv_id":"again"}
                    assert event(sock)["type"] == "thinking"
                    assert event(sock)["type"] == "token"
                    assert event(sock)["type"] == "usage"
                    assert event(sock) == {"type":"conversation_title","conv_id":"again","title":"profile-again"}
                    assert event(sock)["type"] == "end"
                with provider.mutex:
                    assert provider.requests[-3:] == ["profile-default", "title-fixture", "profile-again"]
                    assert "must-not-send" not in provider.requests
                with alternate.mutex:
                    assert alternate.requests == ["review-fixture", "profile-alt"]
                print("PASS: explicit multi-model routing, separate endpoint/key, live route change and no implicit fallback", flush=True)
            finally:
                if server.poll() is None:
                    server.terminate()
                    try:
                        server.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        server.kill()
                        server.wait()
    finally:
        alternate.shutdown()
        alternate.server_close()
        thread.join(timeout=2)


def main():
    binary = os.path.abspath(sys.argv[1])
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    admin, operator, viewer, provider_key = [secrets.token_hex(32) for _ in range(4)]
    provider = Provider(provider_key)
    thread = threading.Thread(target=provider.serve_forever, daemon=True)
    thread.start()
    try:
        with tempfile.TemporaryDirectory(prefix="winkterm-chat-ci-") as directory:
            env = {key: value for key, value in os.environ.items() if not key.upper().startswith("WINKTERM_")}
            env.update({
                "WINKTERM_BIND": f"127.0.0.1:{port}",
                "WINKTERM_DB_PATH": os.path.join(directory, "chat.sqlite3"),
                "WINKTERM_RBAC_USERS_JSON": json.dumps([
                    {"id": "admin", "role": "admin", "token": admin},
                    {"id": "operator", "role": "operator", "token": operator},
                    {"id": "viewer", "role": "viewer", "token": viewer},
                ]),
                "WINKTERM_AI_BASE_URL": f"http://127.0.0.1:{provider.server_port}/v1",
                "WINKTERM_AI_MODEL": "fixture",
                "WINKTERM_AI_API_KEY": provider_key,
                "RUST_LOG": "winkterm_rust=info",
            })
            log = os.path.join(directory, "backend.log")
            with open(log, "wb") as output, subprocess.Popen([binary], env=env,
                    stdin=subprocess.DEVNULL, stdout=output, stderr=subprocess.STDOUT) as server:
                try:
                    deadline = time.monotonic() + 15
                    while True:
                        assert server.poll() is None, "Backend exited before readiness"
                        try:
                            assert api_request(port, "/health")["engine"] == "rust"
                            break
                        except (OSError, urllib.error.URLError):
                            if time.monotonic() >= deadline:
                                raise
                            time.sleep(0.1)
                    exercise(port, provider, admin, operator, viewer)
                except Exception:
                    with open(log, "rb") as diagnostics:
                        diagnostics.seek(max(0, os.path.getsize(log) - 8192))
                        summary = diagnostics.read().decode("utf-8", errors="replace")
                    for secret in (admin, operator, viewer, provider_key):
                        summary = summary.replace(secret, "[REDACTED]")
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
            verify_restart(binary, env, port, admin, operator)
            verify_profiles(binary, env, port, admin, operator, viewer, provider, provider_key)
    finally:
        provider.release_slow.set()
        provider.shutdown()
        provider.server_close()
        thread.join(timeout=2)


if __name__ == "__main__":
    main()
